//! Song ratings: Subsonic userRating parse + setRating, daemon cache update + event,
//! key handling, mirror update on SongRatingChanged, and the MPRIS xesam:userRating value.

mod common;

use std::sync::{Arc, Mutex};

use common::{song, FakeSubsonic, RecordingClient, TestDaemon};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ferrosonic::app::keys::Keymap;
use ferrosonic::app::state::{new_shared_client_state, new_shared_daemon_state, Page};
use ferrosonic::app::App;
use ferrosonic::config::{Config, KeyValue, KeysConfig};
use ferrosonic::daemon::state::PlaybackState;
use ferrosonic::ipc::client::DaemonClient;
use ferrosonic::ipc::{DaemonEvent, DaemonRequest, InProcessClient};
use ferrosonic::mpris::server::{
    build_property_snapshot, spawn_mpris_pump, MprisPlayer, PropertySink,
};
use ferrosonic::subsonic::client::SubsonicClient;
use ferrosonic::subsonic::models::{Child, InternetRadioStation};
use mpris_server::Property;
use serial_test::serial;

type R = Result<(), Box<dyn std::error::Error>>;

fn parse(json: &str) -> Result<Child, serde_json::Error> {
    serde_json::from_str(json)
}

#[test]
fn user_rating_parses_when_present() -> R {
    let c = parse(r#"{"id":"1","title":"t","userRating":4}"#)?;
    assert_eq!(c.user_rating, Some(4));
    Ok(())
}

#[test]
fn user_rating_absent_is_none() -> R {
    assert_eq!(parse(r#"{"id":"1","title":"t"}"#)?.user_rating, None);
    Ok(())
}

#[test]
fn user_rating_out_of_range_reads_as_unrated() -> R {
    for raw in ["0", "6", "200"] {
        let c = parse(&format!(r#"{{"id":"1","title":"t","userRating":{raw}}}"#))?;
        assert_eq!(c.user_rating, None, "userRating {raw}");
    }
    Ok(())
}

#[test]
fn user_rating_survives_a_serde_round_trip_and_is_omitted_when_none() -> R {
    let rated = Child {
        user_rating: Some(3),
        ..Default::default()
    };
    let back = parse(&serde_json::to_string(&rated)?)?;
    assert_eq!(back.user_rating, Some(3));
    let plain = serde_json::to_string(&Child::default())?;
    assert!(!plain.contains("userRating"), "{plain}");
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_rating_sends_id_and_rating_to_the_server() -> R {
    let fake = FakeSubsonic::start().await;
    fake.expect_set_rating().await;
    let c = SubsonicClient::new(&fake.url(), "test", &"test".into())?;
    c.set_rating("a b", 4).await?;
    let reqs = fake.received_requests().await;
    let req = reqs
        .iter()
        .find(|r| r.url.path() == "/rest/setRating")
        .ok_or("setRating not hit")?;
    let pairs: Vec<(String, String)> = req
        .url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    assert!(pairs.contains(&("id".into(), "a b".into())), "{pairs:?}");
    assert!(pairs.contains(&("rating".into(), "4".into())), "{pairs:?}");
    Ok(())
}

#[tokio::test]
#[serial]
async fn daemon_rating_updates_every_cached_copy_and_emits_the_event() -> R {
    let td = TestDaemon::new().await;
    td.fake_subsonic.expect_set_rating().await;
    {
        let mut s = td.state.write().await;
        s.queue = vec![song("s1", "Target"), song("s2", "Other")];
        s.library.random_songs = vec![song("s1", "Target")];
        s.library.starred_songs = vec![song("s1", "Target")];
        s.library
            .album_songs_cache
            .insert("alb".into(), vec![song("s1", "Target")]);
        s.library
            .playlist_songs_cache
            .insert("pl".into(), vec![song("s1", "Target")]);
        s.now_playing.song = Some(song("s1", "Target"));
    }
    let mut rx = td.core.subscribe();

    let stored = td.core.set_song_rating("s1", 4).await?;
    assert_eq!(stored, Some(4));

    let s = td.state.read().await;
    assert_eq!(s.queue[0].user_rating, Some(4));
    assert_eq!(s.queue[1].user_rating, None, "other song untouched");
    assert_eq!(s.library.random_songs[0].user_rating, Some(4));
    assert_eq!(s.library.starred_songs[0].user_rating, Some(4));
    assert_eq!(s.library.album_songs_cache["alb"][0].user_rating, Some(4));
    assert_eq!(s.library.playlist_songs_cache["pl"][0].user_rating, Some(4));
    assert_eq!(
        s.now_playing.song.as_ref().map(|c| c.user_rating),
        Some(Some(4))
    );
    drop(s);

    let ev = rx.recv().await?;
    assert!(
        matches!(ev, DaemonEvent::SongRatingChanged { ref id, rating: Some(4) } if id == "s1"),
        "{ev:?}"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn daemon_rating_zero_clears_and_reports_none() -> R {
    let td = TestDaemon::new().await;
    td.fake_subsonic.expect_set_rating().await;
    {
        let mut s = td.state.write().await;
        let mut rated = song("s1", "T");
        rated.user_rating = Some(5);
        s.queue = vec![rated];
    }
    assert_eq!(td.core.set_song_rating("s1", 0).await?, None);
    assert_eq!(td.state.read().await.queue[0].user_rating, None);
    let reqs = td.fake_subsonic.received_requests().await;
    let req = reqs
        .iter()
        .find(|r| r.url.path() == "/rest/setRating")
        .ok_or("setRating not hit")?;
    assert!(req.url.query().unwrap_or_default().contains("rating=0"));
    Ok(())
}

#[tokio::test]
#[serial]
async fn daemon_rating_rejects_out_of_range_and_radio_without_a_request() {
    let td = TestDaemon::new().await;
    td.fake_subsonic.expect_set_rating().await;
    assert!(td.core.set_song_rating("s1", 6).await.is_err());
    assert!(td.core.set_song_rating("radio:1", 3).await.is_err());
    let reqs = td.fake_subsonic.received_requests().await;
    assert!(!reqs.iter().any(|r| r.url.path() == "/rest/setRating"));
}

#[tokio::test]
#[serial]
async fn daemon_rating_leaves_cache_alone_when_the_server_fails() -> R {
    let td = TestDaemon::new().await;
    td.fake_subsonic.expect_error("setRating", 70, "gone").await;
    td.state.write().await.queue = vec![song("s1", "T")];
    let mut rx = td.core.subscribe();

    assert!(td.core.set_song_rating("s1", 3).await.is_err());

    assert_eq!(td.state.read().await.queue[0].user_rating, None);
    let ev = rx.recv().await?;
    assert!(
        matches!(ev, DaemonEvent::Notification { is_error: true, .. }),
        "{ev:?}"
    );
    Ok(())
}

async fn build_app() -> (App, TestDaemon) {
    let td = TestDaemon::new().await;
    let cfg = td.state.read().await.config.clone();
    let app = App::with_remote_client(Arc::new(InProcessClient::new(td.core.clone())), cfg);
    (app, td)
}

#[tokio::test]
#[serial]
async fn rating_event_updates_the_mirror_and_the_visible_song_lists() {
    let (app, td) = build_app().await;
    {
        let mut s = app.daemon_state.write().await;
        s.queue.push(song("target", "T"));
        s.now_playing.song = Some(song("target", "T"));
    }
    {
        let mut cs = app.client_state.write().await;
        cs.artists.songs.push(song("target", "T"));
        cs.playlists.songs.push(song("target", "T"));
    }
    let client: Arc<dyn DaemonClient> = Arc::new(InProcessClient::new(td.core.clone()));
    let cover = Arc::new(Mutex::new(ferrosonic::ui::cover_art::CoverArtState {
        picker: Some(ratatui_image::picker::Picker::halfblocks()),
        protocol_type: Some(ratatui_image::picker::ProtocolType::Halfblocks),
        cell_size: (8, 16),
        current_id: None,
        image: None,
        protocol: None,
        chafa_cache: None,
    }));
    let ev = DaemonEvent::SongRatingChanged {
        id: "target".into(),
        rating: Some(2),
    };
    ferrosonic::app::apply_event(&app.daemon_state, &app.client_state, &client, &cover, ev).await;

    let ds = app.daemon_state.read().await;
    assert_eq!(ds.queue[0].user_rating, Some(2));
    assert_eq!(
        ds.now_playing.song.as_ref().map(|c| c.user_rating),
        Some(Some(2))
    );
    let cs = app.client_state.read().await;
    assert_eq!(cs.artists.songs[0].user_rating, Some(2));
    assert_eq!(cs.playlists.songs[0].user_rating, Some(2));
}

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

async fn press_all(app: &mut App, codes: &[KeyCode]) -> R {
    for code in codes {
        app.handle_key(key(*code)).await?;
    }
    Ok(())
}

fn rating_requests(reqs: &[DaemonRequest]) -> Vec<(String, u8)> {
    reqs.iter()
        .filter_map(|r| match r {
            DaemonRequest::SetSongRating { id, rating } => Some((id.clone(), *rating)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
#[serial]
async fn n_prefix_then_digit_rates_the_playing_song() -> R {
    let client = RecordingClient::new();
    let mut app = App::with_remote_client(client.clone(), Config::new());
    app.daemon_state.write().await.now_playing.song = Some(song("np", "Now"));
    press_all(&mut app, &[KeyCode::Char('N'), KeyCode::Char('4')]).await?;
    assert_eq!(
        rating_requests(&client.requests().await),
        [("np".into(), 4)]
    );
    assert_eq!(
        app.client_state.read().await.page,
        Page::default(),
        "the digit rated, it did not switch page"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn rebound_prefix_keys_rate_and_the_old_ones_do_not() -> R {
    let client = RecordingClient::new();
    let mut app = App::with_remote_client(client.clone(), Config::new());
    app.daemon_state.write().await.now_playing.song = Some(song("np", "Now"));
    let mut cfg = KeysConfig::new();
    cfg.insert("rate_playing".into(), KeyValue::One("f9".into()));
    cfg.insert("rate_selected".into(), KeyValue::One("f10".into()));
    let (map, warnings) = Keymap::from_config(&cfg);
    assert!(warnings.is_empty(), "{warnings:?}");
    app.client_state.write().await.keymap = Arc::new(map);
    press_all(&mut app, &[KeyCode::Char('N'), KeyCode::Char('4')]).await?;
    press_all(&mut app, &[KeyCode::Char('*'), KeyCode::Char('4')]).await?;
    assert!(rating_requests(&client.requests().await).is_empty());
    press_all(&mut app, &[KeyCode::F(9), KeyCode::Char('2')]).await?;
    assert_eq!(
        rating_requests(&client.requests().await),
        [("np".into(), 2)]
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn star_prefix_then_zero_clears_the_highlighted_queue_song() -> R {
    let client = RecordingClient::new();
    let mut app = App::with_remote_client(client.clone(), Config::new());
    app.daemon_state.write().await.queue = vec![song("q0", "A"), song("q1", "B")];
    {
        let mut cs = app.client_state.write().await;
        cs.page = Page::Queue;
        cs.queue_state.selected = Some(1);
    }
    press_all(&mut app, &[KeyCode::Char('*'), KeyCode::Char('0')]).await?;
    assert_eq!(
        rating_requests(&client.requests().await),
        [("q1".into(), 0)]
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn star_prefix_in_the_lyrics_view_rates_the_playing_song_not_the_hidden_one() -> R {
    let client = RecordingClient::new();
    let mut app = App::with_remote_client(client.clone(), Config::new());
    {
        let mut ds = app.daemon_state.write().await;
        ds.queue = vec![song("q0", "A"), song("q1", "B")];
        ds.now_playing.song = Some(song("np", "Now"));
    }
    {
        let mut cs = app.client_state.write().await;
        cs.page = Page::Queue;
        cs.queue_state.selected = Some(1);
        cs.lyrics.open = true;
    }
    press_all(&mut app, &[KeyCode::Char('*'), KeyCode::Char('3')]).await?;
    assert_eq!(
        rating_requests(&client.requests().await),
        [("np".into(), 3)]
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn non_digit_after_the_prefix_cancels_and_acts_normally() -> R {
    let client = RecordingClient::new();
    let mut app = App::with_remote_client(client.clone(), Config::new());
    app.daemon_state.write().await.now_playing.song = Some(song("np", "Now"));
    press_all(&mut app, &[KeyCode::Char('N'), KeyCode::Char('p')]).await?;
    press_all(&mut app, &[KeyCode::Char('3')]).await?;
    let reqs = client.requests().await;
    assert!(reqs.iter().any(|r| matches!(r, DaemonRequest::TogglePause)));
    assert!(rating_requests(&reqs).is_empty(), "prefix was cancelled");
    assert_eq!(
        app.client_state.read().await.page,
        Page::QuickPlay,
        "3 is a page key again once the prefix is gone"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn rating_keys_send_nothing_without_a_song_or_for_radio() -> R {
    let client = RecordingClient::new();
    let mut app = App::with_remote_client(client.clone(), Config::new());
    press_all(&mut app, &[KeyCode::Char('N'), KeyCode::Char('5')]).await?;
    press_all(&mut app, &[KeyCode::Char('*'), KeyCode::Char('5')]).await?;
    app.daemon_state.write().await.now_playing.song =
        Child::from_radio_station(&InternetRadioStation {
            id: "1".into(),
            name: "R".into(),
            stream_url: "http://r/x".into(),
            home_page_url: None,
        });
    press_all(&mut app, &[KeyCode::Char('N'), KeyCode::Char('5')]).await?;
    assert!(rating_requests(&client.requests().await).is_empty());
    Ok(())
}

#[tokio::test]
#[serial]
async fn esc_after_the_prefix_cancels_it() -> R {
    let client = RecordingClient::new();
    let mut app = App::with_remote_client(client.clone(), Config::new());
    app.daemon_state.write().await.now_playing.song = Some(song("np", "Now"));
    press_all(
        &mut app,
        &[KeyCode::Char('N'), KeyCode::Esc, KeyCode::Char('2')],
    )
    .await?;
    assert!(rating_requests(&client.requests().await).is_empty());
    Ok(())
}

#[tokio::test]
#[serial]
async fn mpris_metadata_carries_the_rating_as_a_fraction() -> R {
    let ds = new_shared_daemon_state(Config::new());
    {
        let mut s = ds.write().await;
        let mut rated = song("a", "A");
        rated.user_rating = Some(4);
        s.queue = vec![rated, song("b", "B")];
        s.queue_position = Some(0);
    }
    let md = build_property_snapshot(&ds)
        .await
        .metadata
        .ok_or("no metadata")?;
    assert_eq!(md.user_rating(), Some(0.8));

    ds.write().await.queue_position = Some(1);
    let md = build_property_snapshot(&ds)
        .await
        .metadata
        .ok_or("no metadata")?;
    assert_eq!(
        md.user_rating(),
        None,
        "unrated track has no xesam:userRating"
    );
    Ok(())
}

struct Recorder {
    player: MprisPlayer,
    pushed: Arc<Mutex<Vec<Vec<Property>>>>,
}

impl PropertySink for Recorder {
    fn player(&self) -> &MprisPlayer {
        &self.player
    }

    async fn push(&self, props: Vec<Property>) -> mpris_server::zbus::Result<()> {
        if let Ok(mut batches) = self.pushed.lock() {
            batches.push(props);
        }
        Ok(())
    }
}

#[tokio::test]
#[serial]
async fn rating_change_pushes_new_metadata_to_mpris() -> R {
    let td = TestDaemon::new().await;
    let client: Arc<dyn DaemonClient> = Arc::new(InProcessClient::new(td.core.clone()));
    let ds = new_shared_daemon_state(Config::new());
    {
        let mut s = ds.write().await;
        s.queue = vec![song("t", "T")];
        s.queue_position = Some(0);
        s.now_playing.song = Some(song("t", "T"));
        s.now_playing.state = PlaybackState::Playing;
    }
    let pushed = Arc::new(Mutex::new(Vec::new()));
    let recorder = Recorder {
        player: MprisPlayer::new(
            ds.clone(),
            new_shared_client_state(&Config::new()),
            client.clone(),
        ),
        pushed: pushed.clone(),
    };
    let pump = spawn_mpris_pump(recorder, &client, ds);

    td.core.event_tx.send(DaemonEvent::SongRatingChanged {
        id: "t".into(),
        rating: Some(5),
    })?;

    let mut seen: Vec<Vec<Property>> = Vec::new();
    for _ in 0..200 {
        seen = pushed.lock().map_err(|e| e.to_string())?.clone();
        if seen.len() >= 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    pump.abort();
    let Some([Property::Metadata(md)]) = seen.get(1).map(Vec::as_slice) else {
        return Err(format!("expected a metadata batch, got {seen:?}").into());
    };
    assert_eq!(md.user_rating(), Some(1.0));
    Ok(())
}
