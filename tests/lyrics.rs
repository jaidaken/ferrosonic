//! Synced lyrics: structuredLyrics parsing, line selection, fetch path by
//! server extension, the once-per-song fetch, and the view's render.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ferrosonic::app::client_state::ClientState;
use ferrosonic::app::keys::Keymap;
use ferrosonic::app::lyrics::{LyricsLoad, LyricsState, LYRICS_CACHE_CAP};
use ferrosonic::app::state::Page;
use ferrosonic::app::App;
use ferrosonic::config::Switch;
use ferrosonic::config::{Config, KeyValue, KeysConfig};
use ferrosonic::daemon::DaemonState;
use ferrosonic::subsonic::client::SubsonicClient;
use ferrosonic::subsonic::models::{LyricLine, Lyrics};
use serde_json::json;
use serial_test::serial;
use std::time::Duration;
use testkit::{render_styled, song, FakeSubsonic};

type R = Result<(), Box<dyn std::error::Error>>;

fn synced(starts: &[i32], offset: Option<i32>) -> Lyrics {
    Lyrics {
        lang: "eng".into(),
        offset,
        synced: true,
        line: starts
            .iter()
            .enumerate()
            .map(|(i, s)| LyricLine {
                start: Some(*s),
                value: format!("<<{i:02}>>"),
            })
            .collect(),
    }
}

fn plain(n: usize) -> Lyrics {
    Lyrics {
        lang: "und".into(),
        offset: None,
        synced: false,
        line: (0..n)
            .map(|i| LyricLine {
                start: None,
                value: format!("<<{i:02}>>"),
            })
            .collect(),
    }
}

// parsing

#[test]
fn parses_synced_structured_lyrics() -> R {
    let l: Lyrics = serde_json::from_value(json!({
        "displayArtist": "A", "displayTitle": "T", "lang": "eng", "offset": -100, "synced": true,
        "line": [{"start": 0, "value": "one"}, {"start": 1500, "value": "two"}]
    }))?;
    assert!(l.synced);
    assert_eq!(l.offset, Some(-100));
    assert_eq!(l.line.len(), 2);
    assert_eq!(l.line[1].start, Some(1500));
    assert_eq!(l.line[1].value, "two");
    Ok(())
}

#[test]
fn parses_unsynced_structured_lyrics_without_start() -> R {
    let l: Lyrics = serde_json::from_value(json!({
        "lang": "und", "synced": false,
        "line": [{"value": "a"}, {"value": "b"}]
    }))?;
    assert!(!l.synced);
    assert_eq!(l.offset, None);
    assert!(l.line.iter().all(|x| x.start.is_none()));
    Ok(())
}

#[test]
fn lyrics_round_trip_through_ipc_json() -> R {
    let l = synced(&[0, 900], Some(50));
    let back: Lyrics = serde_json::from_str(&serde_json::to_string(&l)?)?;
    assert_eq!(back, l);
    Ok(())
}

#[test]
fn from_plain_keeps_lines_and_rejects_blank_text() -> R {
    let l = Lyrics::from_plain("a\r\nb\n\nc").ok_or("text with lines gives lyrics")?;
    assert!(!l.synced);
    assert_eq!(
        l.line.iter().map(|x| x.value.as_str()).collect::<Vec<_>>(),
        ["a", "b", "", "c"]
    );
    assert!(Lyrics::from_plain("").is_none());
    assert!(Lyrics::from_plain("  \n \n").is_none());
    Ok(())
}

#[test]
fn best_of_prefers_synced_and_skips_empty_tracks() -> R {
    let empty = Lyrics {
        synced: true,
        ..Lyrics::default()
    };
    let got = Lyrics::best_of(vec![empty, plain(2), synced(&[0], None)])
        .ok_or("a non-empty track wins")?;
    assert!(got.synced);
    let got = Lyrics::best_of(vec![plain(3), plain(2)]).ok_or("the longer plain track wins")?;
    assert_eq!(got.line.len(), 3);
    assert!(Lyrics::best_of(vec![Lyrics::default()]).is_none());
    assert!(Lyrics::best_of(Vec::new()).is_none());
    Ok(())
}

// line selection

#[test]
fn current_line_is_none_before_the_first_line() {
    let l = synced(&[1000, 2000], None);
    assert_eq!(l.current_line(0.0), None);
    assert_eq!(l.current_line(0.999), None);
}

#[test]
fn current_line_switches_exactly_at_the_start_time() {
    let l = synced(&[1000, 2000, 3000], None);
    assert_eq!(l.current_line(1.0), Some(0));
    assert_eq!(l.current_line(1.999), Some(0));
    assert_eq!(l.current_line(2.0), Some(1));
    assert_eq!(l.current_line(99.0), Some(2));
}

#[test]
fn positive_offset_shows_lines_sooner_negative_later() {
    let sooner = synced(&[10_000], Some(500));
    assert_eq!(sooner.current_line(9.4), None);
    assert_eq!(sooner.current_line(9.5), Some(0));
    let later = synced(&[10_000], Some(-500));
    assert_eq!(later.current_line(10.4), None);
    assert_eq!(later.current_line(10.5), Some(0));
}

#[test]
fn unsynced_and_nan_positions_have_no_current_line() {
    assert_eq!(plain(3).current_line(5.0), None);
    assert_eq!(synced(&[0], None).current_line(f64::NAN), None);
}

// fetch path

async fn client(fake: &FakeSubsonic) -> Result<SubsonicClient, Box<dyn std::error::Error>> {
    Ok(SubsonicClient::new(&fake.url(), "test", &"test".into())?)
}

#[tokio::test]
#[serial]
async fn song_lyrics_extension_selects_structured_lookup() -> R {
    let fake = FakeSubsonic::start().await;
    fake.expect_open_subsonic_extensions(&["songLyrics"]).await;
    fake.expect_lyrics_by_song_id(json!([
        {"lang": "eng", "synced": false, "line": [{"value": "plain"}]},
        {"lang": "eng", "synced": true, "offset": 0, "line": [{"start": 5, "value": "timed"}]}
    ]))
    .await;
    fake.expect_legacy_lyrics("legacy").await;
    let got = client(&fake)
        .await?
        .get_lyrics("s1", "Art", "Tit")
        .await?
        .ok_or("lyrics returned")?;
    assert!(got.synced, "the synced track wins");
    assert_eq!(got.line[0].value, "timed");
    assert_eq!(fake.request_count("getLyricsBySongId").await, 1);
    assert_eq!(fake.request_count("getLyrics").await, 0);
    let reqs = fake.received_requests().await;
    let q = reqs
        .iter()
        .find(|r| r.url.path() == "/rest/getLyricsBySongId")
        .ok_or("getLyricsBySongId request received")?
        .url
        .query()
        .unwrap_or_default()
        .to_string();
    assert!(q.contains("id=s1"), "song id sent; was {q}");
    Ok(())
}

#[tokio::test]
#[serial]
async fn without_the_extension_the_legacy_lookup_sends_artist_and_title() -> R {
    let fake = FakeSubsonic::start().await;
    fake.expect_open_subsonic_extensions(&["playbackReport"])
        .await;
    fake.expect_legacy_lyrics("first\nsecond").await;
    fake.expect_lyrics_by_song_id(json!([])).await;
    let got = client(&fake)
        .await?
        .get_lyrics("s1", "Art ist", "Tit")
        .await?
        .ok_or("lyrics returned")?;
    assert!(!got.synced);
    assert_eq!(got.line.len(), 2);
    assert_eq!(fake.request_count("getLyricsBySongId").await, 0);
    let reqs = fake.received_requests().await;
    let q = reqs
        .iter()
        .find(|r| r.url.path() == "/rest/getLyrics")
        .ok_or("getLyrics request received")?
        .url
        .query()
        .unwrap_or_default()
        .to_string();
    assert!(
        q.contains("artist=Art%20ist") && q.contains("title=Tit"),
        "artist and title sent; was {q}"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_server_without_the_extension_call_falls_back_to_legacy() -> R {
    let fake = FakeSubsonic::start().await;
    fake.expect_error("getOpenSubsonicExtensions", 70, "unknown")
        .await;
    fake.expect_legacy_lyrics("only text").await;
    let got = client(&fake)
        .await?
        .get_lyrics("s1", "A", "T")
        .await?
        .ok_or("legacy lyrics returned")?;
    assert_eq!(got.line[0].value, "only text");
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_failed_login_on_the_probe_does_not_turn_the_extension_off() -> R {
    let fake = FakeSubsonic::start().await;
    fake.expect_error_once(
        "getOpenSubsonicExtensions",
        40,
        "Wrong username or password",
    )
    .await;
    fake.expect_open_subsonic_extensions(&["songLyrics"]).await;
    fake.expect_lyrics_by_song_id(json!([
        {"lang": "eng", "synced": false, "line": [{"value": "structured"}]}
    ]))
    .await;
    fake.expect_legacy_lyrics("legacy").await;
    let c = client(&fake).await?;
    assert!(
        c.get_lyrics("s1", "A", "T").await.is_err(),
        "the login error reaches the caller"
    );
    let got = c
        .get_lyrics("s1", "A", "T")
        .await?
        .ok_or("lyrics returned")?;
    assert_eq!(
        got.line[0].value, "structured",
        "the probe ran again and found songLyrics"
    );
    assert_eq!(fake.request_count("getLyrics").await, 0);
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_proxy_error_page_on_the_probe_does_not_turn_the_extension_off() -> R {
    let fake = FakeSubsonic::start().await;
    fake.expect_status_once("getOpenSubsonicExtensions", 502)
        .await;
    fake.expect_open_subsonic_extensions(&["songLyrics"]).await;
    fake.expect_lyrics_by_song_id(json!([
        {"lang": "eng", "synced": false, "line": [{"value": "structured"}]}
    ]))
    .await;
    fake.expect_legacy_lyrics("legacy").await;
    let c = client(&fake).await?;
    assert!(
        c.get_lyrics("s1", "A", "T").await.is_err(),
        "the 502 reaches the caller"
    );
    let got = c
        .get_lyrics("s1", "A", "T")
        .await?
        .ok_or("lyrics returned")?;
    assert_eq!(got.line[0].value, "structured");
    Ok(())
}

#[tokio::test]
#[serial]
async fn login_rate_limit_and_portal_pages_on_the_probe_do_not_turn_the_extension_off() -> R {
    // 200 = a captive portal's HTML page in place of the Subsonic JSON
    for status in [401, 403, 408, 429, 200] {
        let fake = FakeSubsonic::start().await;
        fake.expect_status_once("getOpenSubsonicExtensions", status)
            .await;
        fake.expect_open_subsonic_extensions(&["songLyrics"]).await;
        fake.expect_lyrics_by_song_id(json!([
            {"lang": "eng", "synced": false, "line": [{"value": "structured"}]}
        ]))
        .await;
        fake.expect_legacy_lyrics("legacy").await;
        let c = client(&fake).await?;
        assert!(
            c.get_lyrics("s1", "A", "T").await.is_err(),
            "HTTP {status} reaches the caller"
        );
        let got = c
            .get_lyrics("s1", "A", "T")
            .await?
            .ok_or("lyrics returned")?;
        assert_eq!(
            got.line[0].value, "structured",
            "HTTP {status}: the probe ran again"
        );
    }
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_server_without_the_route_has_no_extension() -> R {
    let fake = FakeSubsonic::start().await; // no extensions mock: HTTP 404
    fake.expect_legacy_lyrics("only text").await;
    let c = client(&fake).await?;
    let got = c
        .get_lyrics("s1", "A", "T")
        .await?
        .ok_or("legacy lyrics returned")?;
    assert_eq!(got.line[0].value, "only text");
    c.get_lyrics("s2", "A", "T").await?;
    assert_eq!(
        fake.request_count("getOpenSubsonicExtensions").await,
        1,
        "the answer is kept"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn an_unknown_method_answer_means_no_extension() -> R {
    let fake = FakeSubsonic::start().await;
    fake.expect_error("getOpenSubsonicExtensions", 0, "Unknown method")
        .await;
    fake.expect_legacy_lyrics("only text").await;
    let c = client(&fake).await?;
    let got = c
        .get_lyrics("s1", "A", "T")
        .await?
        .ok_or("legacy lyrics returned")?;
    assert_eq!(got.line[0].value, "only text");
    c.get_lyrics("s2", "A", "T").await?;
    assert_eq!(
        fake.request_count("getOpenSubsonicExtensions").await,
        1,
        "the answer is kept"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn the_extension_probe_runs_once_per_client() -> R {
    let fake = FakeSubsonic::start().await;
    fake.expect_open_subsonic_extensions(&["songLyrics"]).await;
    fake.expect_lyrics_by_song_id(json!([])).await;
    let c = client(&fake).await?;
    assert!(c.get_lyrics("a", "", "").await?.is_none());
    assert!(c.clone().get_lyrics("b", "", "").await?.is_none());
    assert_eq!(fake.request_count("getOpenSubsonicExtensions").await, 1);
    assert_eq!(fake.request_count("getLyricsBySongId").await, 2);
    Ok(())
}

#[tokio::test]
#[serial]
async fn legacy_lookup_with_no_text_is_none() -> R {
    let fake = FakeSubsonic::start().await;
    fake.expect_open_subsonic_extensions(&[]).await;
    fake.expect_legacy_lyrics("").await;
    assert!(client(&fake)
        .await?
        .get_lyrics("s1", "A", "T")
        .await?
        .is_none());
    Ok(())
}

// view state

fn key(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, KeyModifiers::NONE)
}

const PAGE_ROWS: usize = 10;

fn press(s: &mut LyricsState, map: &Keymap, c: KeyCode) -> bool {
    s.handle_action(map.lyrics_action(&key(c), s.open), PAGE_ROWS)
}

#[test]
fn keys_open_scroll_and_close_the_view() {
    let map = Keymap::default();
    let mut s = LyricsState::default();
    assert!(
        !press(&mut s, &map, KeyCode::Char('j')),
        "closed view ignores j"
    );
    assert!(
        !press(&mut s, &map, KeyCode::Esc),
        "closed view ignores Esc"
    );
    assert!(press(&mut s, &map, KeyCode::Char('y')));
    assert!(s.open);
    assert!(press(&mut s, &map, KeyCode::Char('j')));
    assert!(press(&mut s, &map, KeyCode::Down));
    assert_eq!(s.scroll, 2);
    assert!(press(&mut s, &map, KeyCode::Char('k')));
    assert_eq!(s.scroll, 1);
    assert!(press(&mut s, &map, KeyCode::PageDown));
    assert_eq!(s.scroll, 11);
    assert!(press(&mut s, &map, KeyCode::PageUp));
    assert_eq!(s.scroll, 1);
    assert!(press(&mut s, &map, KeyCode::End));
    assert_eq!(s.scroll, usize::MAX);
    assert!(press(&mut s, &map, KeyCode::Home));
    assert_eq!(s.scroll, 0);
    assert!(press(&mut s, &map, KeyCode::Up), "scroll stops at the top");
    assert_eq!(s.scroll, 0);
    assert!(
        !press(&mut s, &map, KeyCode::Char('p')),
        "other keys pass through"
    );
    assert!(press(&mut s, &map, KeyCode::Esc));
    assert!(!s.open);
    s.open_view();
    assert!(press(&mut s, &map, KeyCode::Char('y')));
    assert!(!s.open, "y closes an open view");
}

#[test]
fn page_keys_move_by_the_height_handed_in() {
    let map = Keymap::default();
    let mut s = LyricsState::default();
    s.open_view();
    s.handle_action(map.lyrics_action(&key(KeyCode::PageDown), true), 4);
    assert_eq!(s.scroll, 4);
    s.handle_action(map.lyrics_action(&key(KeyCode::PageUp), true), 3);
    assert_eq!(s.scroll, 1);
}

#[test]
fn rebound_lyrics_keys_drive_the_view_and_the_old_ones_stop() {
    let mut cfg = KeysConfig::new();
    cfg.insert("lyrics".into(), KeyValue::One("f7".into()));
    cfg.insert("lyrics_close".into(), KeyValue::One("q".into()));
    cfg.insert("page_down".into(), KeyValue::One("f8".into()));
    let (map, warnings) = Keymap::from_config(&cfg);
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut s = LyricsState::default();
    assert!(
        !press(&mut s, &map, KeyCode::Char('y')),
        "old toggle key is free"
    );
    assert!(press(&mut s, &map, KeyCode::F(7)));
    assert!(s.open);
    assert!(press(&mut s, &map, KeyCode::F(8)));
    assert_eq!(s.scroll, PAGE_ROWS);
    assert!(
        !press(&mut s, &map, KeyCode::PageDown),
        "old page key is free"
    );
    assert!(!press(&mut s, &map, KeyCode::Esc), "old close key is free");
    assert!(press(&mut s, &map, KeyCode::Char('q')));
    assert!(!s.open);
}

#[test]
fn cache_evicts_the_oldest_song_and_failed_fetches_retry_on_reopen() {
    let mut s = LyricsState::default();
    for i in 0..=LYRICS_CACHE_CAP {
        s.set(format!("id{i}"), LyricsLoad::Missing);
    }
    assert!(s.get("id0").is_none(), "oldest evicted");
    assert!(s.get("id1").is_some());
    assert!(s.get(&format!("id{LYRICS_CACHE_CAP}")).is_some());
    s.set("bad".into(), LyricsLoad::Failed);
    s.set("ok".into(), LyricsLoad::Missing);
    s.open_view();
    assert!(s.get("bad").is_none(), "failed fetch dropped for retry");
    assert!(s.get("ok").is_some(), "good entries stay");
}

// app flow

async fn app_on(fake: &FakeSubsonic) -> (App, tempfile::TempDir) {
    let dir = testkit::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", dir.path());
    let mut config = Config::new();
    config.daemon = Switch::Off;
    config.base_url = fake.url();
    config.username = "test".into();
    config.password = "test".into();
    (App::new(&config), dir)
}

async fn wait_ready(app: &App, id: &str) -> bool {
    for _ in 0..300 {
        if matches!(
            app.client_state.read().await.lyrics.get(id),
            Some(LyricsLoad::Ready(_))
        ) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

#[tokio::test]
#[serial]
async fn fetch_runs_once_per_song_and_only_while_the_view_is_open() {
    let fake = FakeSubsonic::start().await;
    fake.expect_open_subsonic_extensions(&["songLyrics"]).await;
    fake.expect_lyrics_by_song_id(json!([
        {"lang": "eng", "synced": true, "line": [{"start": 0, "value": "hi"}]}
    ]))
    .await;
    let (app, _dir) = app_on(&fake).await;
    app.daemon_state.write().await.now_playing.song = Some(song("s1", "One"));

    app.poll_lyrics().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        fake.request_count("getLyricsBySongId").await,
        0,
        "view closed"
    );

    app.client_state.write().await.lyrics.open_view();
    for _ in 0..3 {
        app.poll_lyrics().await;
    }
    assert!(wait_ready(&app, "s1").await);
    app.poll_lyrics().await;
    assert_eq!(fake.request_count("getLyricsBySongId").await, 1);

    app.daemon_state.write().await.now_playing.song = Some(song("s2", "Two"));
    app.poll_lyrics().await;
    assert!(wait_ready(&app, "s2").await);
    assert_eq!(fake.request_count("getLyricsBySongId").await, 2);

    app.daemon_state.write().await.now_playing.song = Some(song("s1", "One"));
    app.poll_lyrics().await;
    assert_eq!(
        fake.request_count("getLyricsBySongId").await,
        2,
        "a cached song is not fetched again"
    );
}

#[tokio::test]
#[serial]
async fn a_failed_fetch_is_recorded_as_failed() {
    let fake = FakeSubsonic::start().await;
    fake.expect_open_subsonic_extensions(&["songLyrics"]).await;
    fake.expect_error("getLyricsBySongId", 0, "boom").await;
    let (app, _dir) = app_on(&fake).await;
    app.daemon_state.write().await.now_playing.song = Some(song("s1", "One"));
    app.client_state.write().await.lyrics.open_view();
    app.poll_lyrics().await;
    let mut failed = false;
    for _ in 0..300 {
        failed = app.client_state.read().await.lyrics.get("s1") == Some(&LyricsLoad::Failed);
        if failed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(failed, "fetch error recorded as Failed");
}

#[tokio::test]
#[serial]
async fn y_toggles_the_view_and_a_page_key_closes_it() -> R {
    let fake = FakeSubsonic::start().await;
    let (mut app, _dir) = app_on(&fake).await;
    app.handle_key(key(KeyCode::Char('y'))).await?;
    assert!(app.client_state.read().await.lyrics.open);
    app.handle_key(key(KeyCode::Char('y'))).await?;
    assert!(!app.client_state.read().await.lyrics.open);
    app.handle_key(key(KeyCode::Char('y'))).await?;
    app.handle_key(key(KeyCode::Char('2'))).await?;
    let cs = app.client_state.read().await;
    assert!(!cs.lyrics.open, "page switch closes the view");
    assert_eq!(cs.page, Page::Queue);
    Ok(())
}

#[tokio::test]
#[serial]
async fn the_open_view_scrolls_and_closes_through_the_keymap() -> R {
    let fake = FakeSubsonic::start().await;
    let (mut app, _dir) = app_on(&fake).await;
    let mut cfg = KeysConfig::new();
    cfg.insert("lyrics".into(), KeyValue::One("f7".into()));
    cfg.insert("down".into(), KeyValue::One("x".into()));
    let (map, warnings) = Keymap::from_config(&cfg);
    assert!(warnings.is_empty(), "{warnings:?}");
    app.client_state.write().await.keymap = std::sync::Arc::new(map);
    app.handle_key(key(KeyCode::Char('y'))).await?;
    assert!(
        !app.client_state.read().await.lyrics.open,
        "old key is free"
    );
    app.handle_key(key(KeyCode::F(7))).await?;
    assert!(app.client_state.read().await.lyrics.open);
    app.handle_key(key(KeyCode::Char('x'))).await?;
    assert_eq!(app.client_state.read().await.lyrics.scroll, 1);
    app.handle_key(key(KeyCode::Char('j'))).await?;
    assert_eq!(app.client_state.read().await.lyrics.scroll, 1, "j unbound");
    app.handle_key(key(KeyCode::Esc)).await?;
    assert!(!app.client_state.read().await.lyrics.open);
    Ok(())
}

#[tokio::test]
#[serial]
async fn page_keys_do_nothing_behind_the_open_view() -> R {
    let fake = FakeSubsonic::start().await;
    let (mut app, _dir) = app_on(&fake).await;
    {
        let mut ds = app.daemon_state.write().await;
        ds.queue = vec![song("a", "A"), song("b", "B")];
        ds.queue_position = None;
    }
    {
        let mut cs = app.client_state.write().await;
        cs.page = Page::Queue;
        cs.queue_state.selected = Some(0);
    }
    app.handle_key(key(KeyCode::Char('y'))).await?;
    app.handle_key(key(KeyCode::Char('d'))).await?;
    assert_eq!(
        app.daemon_state.read().await.queue.len(),
        2,
        "d must not remove"
    );
    assert_eq!(app.client_state.read().await.queue_state.selected, Some(0));
    Ok(())
}

#[tokio::test]
#[serial]
async fn mouse_wheel_scrolls_the_open_view() -> R {
    let fake = FakeSubsonic::start().await;
    let (mut app, _dir) = app_on(&fake).await;
    app.client_state.write().await.lyrics.open_view();
    let wheel = |kind| MouseEvent {
        kind,
        column: 5,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    app.handle_mouse(wheel(MouseEventKind::ScrollDown)).await?;
    assert_eq!(app.client_state.read().await.lyrics.scroll, 3);
    app.handle_mouse(wheel(MouseEventKind::ScrollUp)).await?;
    assert_eq!(app.client_state.read().await.lyrics.scroll, 0);
    Ok(())
}

// render

const W: u16 = 80;
const H: u16 = 30;
/// Screen row of the first inner content row: header 1 + block border 1.
const FIRST_ROW: u16 = 2;
/// Inner rows of the view at H = 30: 30 - header 1 - now-playing 7 - footer 2 - borders 2.
const INNER: u16 = 18;

fn view(lyrics: Option<LyricsLoad>) -> (DaemonState, ClientState) {
    let mut daemon = DaemonState::new(Config::new());
    daemon.config.theme = "default".into();
    daemon.now_playing.song = Some(song("s1", "Tune"));
    let mut client = ClientState::default();
    client.lyrics.open_view();
    if let Some(l) = lyrics {
        client.lyrics.set("s1".into(), l);
    }
    (daemon, client)
}

#[test]
fn synced_view_keeps_the_current_line_centred_and_highlighted() -> R {
    let starts: Vec<i32> = (0..40).map(|i| i * 1000).collect();
    let (mut daemon, mut client) = view(Some(LyricsLoad::Ready(synced(&starts, None))));
    daemon.now_playing.position = 20.5;
    let c = *client.settings_state.theme_colors();
    let s = render_styled(W, H, &daemon, &mut client);
    let cur = s.row_of("<<20>>").ok_or("lyric row rendered")?;
    assert_eq!(cur, FIRST_ROW + INNER / 2, "current line sits mid-view");
    assert!(s.row_has_fg(cur, c.playing));
    assert!(s.row_has_fg(s.row_of("<<19>>").ok_or("lyric row rendered")?, c.played));
    assert!(s.row_has_fg(s.row_of("<<21>>").ok_or("lyric row rendered")?, c.song));
    assert!(
        s.row_of("<<10>>").is_none(),
        "lines above the window are gone"
    );
    assert!(
        s.text().contains("Lyrics - Test Artist - Tune"),
        "title names the song"
    );
    Ok(())
}

#[test]
fn before_the_first_line_nothing_is_highlighted_and_the_first_line_waits_mid_view() -> R {
    let (mut daemon, mut client) = view(Some(LyricsLoad::Ready(synced(&[5000, 9000], None))));
    daemon.now_playing.position = 1.0;
    let c = *client.settings_state.theme_colors();
    let s = render_styled(W, H, &daemon, &mut client);
    let first = s.row_of("<<00>>").ok_or("lyric row rendered")?;
    assert_eq!(first, FIRST_ROW + INNER / 2);
    assert!(!s.row_has_fg(first, c.playing));
    Ok(())
}

#[test]
fn offset_moves_the_highlight_in_the_render() -> R {
    let (mut daemon, mut client) = view(Some(LyricsLoad::Ready(synced(&[0, 10_000], Some(2000)))));
    daemon.now_playing.position = 8.0;
    let c = *client.settings_state.theme_colors();
    let s = render_styled(W, H, &daemon, &mut client);
    assert!(s.row_has_fg(s.row_of("<<01>>").ok_or("lyric row rendered")?, c.playing));
    Ok(())
}

#[test]
fn unsynced_view_scrolls_and_clamps_the_offset() {
    let (daemon, mut client) = view(Some(LyricsLoad::Ready(plain(40))));
    client.lyrics.scroll = 5;
    let s = render_styled(W, H, &daemon, &mut client);
    assert_eq!(s.row_of("<<05>>"), Some(FIRST_ROW));
    assert!(s.row_of("<<04>>").is_none());
    client.lyrics.scroll = 1000;
    let s = render_styled(W, H, &daemon, &mut client);
    assert_eq!(
        client.lyrics.scroll,
        40 - usize::from(INNER),
        "clamped on render"
    );
    assert!(s.row_of("<<39>>").is_some(), "last line visible");
    assert_eq!(s.row_of("<<22>>"), Some(FIRST_ROW));
}

#[test]
fn view_states_each_show_their_message() {
    for (load, text) in [
        (None, "Loading lyrics"),
        (Some(LyricsLoad::Loading), "Loading lyrics"),
        (Some(LyricsLoad::Missing), "No lyrics for this song"),
        (Some(LyricsLoad::Failed), "Could not load lyrics"),
    ] {
        let (daemon, mut client) = view(load);
        let s = render_styled(W, H, &daemon, &mut client);
        assert!(s.text().contains(text), "expected {text:?}\n{}", s.text());
    }
    let (mut daemon, mut client) = view(None);
    daemon.now_playing.song = None;
    let s = render_styled(W, H, &daemon, &mut client);
    assert!(s.text().contains("nothing from the library is playing"));
}

#[test]
fn open_view_replaces_the_page_and_its_footer_keys() {
    let (mut daemon, mut client) = view(Some(LyricsLoad::Missing));
    daemon.queue = vec![song("q1", "QueuedSong")];
    client.page = Page::Queue;
    let s = render_styled(120, H, &daemon, &mut client);
    assert!(s.row_of("QueuedSong").is_none(), "queue page hidden");
    assert!(s.text().contains("Close lyrics"));
    client.lyrics.open = false;
    let s = render_styled(120, H, &daemon, &mut client);
    assert!(s.row_of("QueuedSong").is_some(), "page back after close");
    assert!(s.text().contains("y:Lyrics"), "global hint lists y");
}

#[test]
fn footer_hints_read_the_rebound_lyrics_keys() {
    let mut cfg = KeysConfig::new();
    cfg.insert("lyrics".into(), KeyValue::One("f7".into()));
    cfg.insert("lyrics_close".into(), KeyValue::One("q".into()));
    let (map, warnings) = Keymap::from_config(&cfg);
    assert!(warnings.is_empty(), "{warnings:?}");
    let (daemon, mut client) = view(Some(LyricsLoad::Missing));
    client.keymap = std::sync::Arc::new(map);
    let s = render_styled(120, H, &daemon, &mut client);
    assert!(s.text().contains("F7/q:Close lyrics"), "open view hint");
    client.lyrics.open = false;
    let s = render_styled(120, H, &daemon, &mut client);
    assert!(s.text().contains("F7:Lyrics"), "global hint");
    assert!(!s.text().contains("y:Lyrics"));
}
