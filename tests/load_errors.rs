//! A load the music server refuses shows the server's reason, not "no songs".

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ferrosonic::app::page_state::LibraryView;
use ferrosonic::app::state::Page;
use ferrosonic::app::App;
use ferrosonic::config::Config;
use ferrosonic::ipc::client::InProcessClient;
use ferrosonic::subsonic::models::{Album, Artist, Playlist};
use serial_test::serial;
use testkit::TestDaemon;

type R = Result<(), Box<dyn std::error::Error>>;

const REASON: &str = "the disk is on fire";

fn json<T: serde::de::DeserializeOwned>(id: &str) -> T {
    let value = serde_json::json!({ "id": id, "name": id, "albumCount": 1 });
    serde_json::from_value(value).expect("model from its ID and name")
}

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// An app that talks to a daemon whose music server refuses every load.
async fn refused(page: Page) -> (App, TestDaemon) {
    let td = TestDaemon::new().await;
    for endpoint in [
        "getAlbum",
        "getArtist",
        "getPlaylist",
        "search3",
        "getAlbumList2",
    ] {
        td.fake_subsonic.expect_error(endpoint, 0, REASON).await;
    }
    let client = Arc::new(InProcessClient::new(td.core.clone()));
    let app = App::with_remote_client(client, Config::new());
    app.bootstrap_and_pump().await;
    app.client_state.write().await.page = page;
    (app, td)
}

/// Wait for the first error, then for a later message that would hide it.
async fn shown_error(app: &App) -> String {
    let error = || async {
        let cs = app.client_state.read().await;
        let note = cs.notification.as_ref().filter(|n| n.is_error);
        note.map(|n| n.message.clone())
    };
    for _ in 0..250 {
        if error().await.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    error().await.unwrap_or_default()
}

#[tokio::test]
#[serial]
async fn playing_an_album_shows_why_it_did_not_load() -> R {
    let (mut app, _td) = refused(Page::Library).await;
    {
        let mut cs = app.client_state.write().await;
        cs.artists.view = LibraryView::AlbumList;
        cs.artists.albums = vec![json::<Album>("a")];
        cs.artists.album_selected = Some(0);
    }
    app.handle_key(press(KeyCode::Enter)).await?;
    let shown = shown_error(&app).await;
    assert!(shown.contains(REASON), "{shown}");
    Ok(())
}

#[tokio::test]
#[serial]
async fn opening_a_playlist_shows_why_it_did_not_load() -> R {
    let (mut app, _td) = refused(Page::Playlists).await;
    app.daemon_state.write().await.library.playlists = vec![json::<Playlist>("p")];
    app.client_state.write().await.playlists.selected_playlist = Some(0);
    app.handle_key(press(KeyCode::Enter)).await?;
    let shown = shown_error(&app).await;
    assert!(shown.contains(REASON), "{shown}");
    Ok(())
}

#[tokio::test]
#[serial]
async fn expanding_an_artist_shows_why_the_albums_did_not_load() -> R {
    let (mut app, _td) = refused(Page::Library).await;
    app.daemon_state.write().await.library.artists = vec![json::<Artist>("x")];
    app.client_state.write().await.artists.selected_index = Some(0);
    app.handle_key(press(KeyCode::Enter)).await?;
    let shown = shown_error(&app).await;
    assert!(shown.contains(REASON), "{shown}");
    assert!(app.client_state.read().await.artists.expanded.is_empty());
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_failed_search_or_album_list_shows_why() -> R {
    for (page_key, filtering) in [(KeyCode::Char('v'), false), (KeyCode::Char('q'), true)] {
        let (mut app, _td) = refused(Page::Library).await;
        app.client_state.write().await.artists.filter_active = filtering;
        app.handle_key(press(page_key)).await?;
        let shown = shown_error(&app).await;
        assert!(shown.contains(REASON), "{page_key:?}: {shown}");
    }
    Ok(())
}
