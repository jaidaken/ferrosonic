//! Bound keys drive the handlers: remaps, Page Up/Down/Home/End bounds, random album.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ferrosonic::app::settings_rows::{SettingsField, SettingsRow, SettingsSection};
use ferrosonic::app::App;
use ferrosonic::config::Switch;
use ferrosonic::config::{Config, KeyValue};
use ferrosonic::ipc::protocol::DaemonRequest;
use ferrosonic::subsonic::models::{Artist, Child};
use ratatui::layout::Rect;
use serial_test::serial;

use testkit::RecordingClient;

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

fn song(id: &str) -> Child {
    Child {
        id: id.into(),
        title: id.into(),
        ..Child::default()
    }
}

fn config_with(keys: &[(&str, &str)]) -> Config {
    let mut config = Config::new();
    config.daemon = Switch::Off;
    for (action, k) in keys {
        config
            .keys
            .insert((*action).into(), KeyValue::One((*k).into()));
    }
    config
}

/// App on the in-process client, a ten-row list pane (12 high with borders).
async fn local_app(keys: &[(&str, &str)]) -> (App, tempfile::TempDir) {
    let tempdir = testkit::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let app = App::new(&config_with(keys));
    {
        let mut cs = app.client_state.write().await;
        let pane = Rect::new(0, 0, 80, 12);
        cs.layout.content = pane;
        cs.layout.content_left = Some(pane);
        cs.layout.content_right = Some(pane);
    }
    (app, tempdir)
}

async fn press(app: &mut App, code: KeyCode) -> Result<(), ferrosonic::error::Error> {
    app.handle_key(key(code)).await
}

#[tokio::test]
#[serial]
async fn queue_page_keys_move_by_the_visible_height_and_stop_at_the_ends(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _dir) = local_app(&[]).await;
    app.daemon_state.write().await.queue = (0..50).map(|i| song(&format!("q{i}"))).collect();
    press(&mut app, KeyCode::F(2)).await?;
    press(&mut app, KeyCode::PageDown).await?;
    assert_eq!(app.client_state.read().await.queue_state.selected, Some(10));
    for _ in 0..10 {
        press(&mut app, KeyCode::PageDown).await?;
    }
    assert_eq!(
        app.client_state.read().await.queue_state.selected,
        Some(49),
        "clamps at the last row"
    );
    press(&mut app, KeyCode::PageUp).await?;
    assert_eq!(app.client_state.read().await.queue_state.selected, Some(39));
    press(&mut app, KeyCode::Home).await?;
    assert_eq!(app.client_state.read().await.queue_state.selected, Some(0));
    press(&mut app, KeyCode::PageUp).await?;
    assert_eq!(
        app.client_state.read().await.queue_state.selected,
        Some(0),
        "clamps at the first row"
    );
    press(&mut app, KeyCode::End).await?;
    assert_eq!(app.client_state.read().await.queue_state.selected, Some(49));
    Ok(())
}

#[tokio::test]
#[serial]
async fn queue_page_keys_on_an_empty_queue_select_nothing() -> Result<(), Box<dyn std::error::Error>>
{
    let (mut app, _dir) = local_app(&[]).await;
    press(&mut app, KeyCode::F(2)).await?;
    for code in [
        KeyCode::PageDown,
        KeyCode::PageUp,
        KeyCode::Home,
        KeyCode::End,
    ] {
        press(&mut app, code).await?;
    }
    assert_eq!(app.client_state.read().await.queue_state.selected, None);
    Ok(())
}

#[tokio::test]
#[serial]
async fn queue_page_keys_use_the_unlaid_out_height_of_one_row(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _dir) = local_app(&[]).await;
    app.client_state.write().await.layout.content = Rect::default();
    app.daemon_state.write().await.queue = (0..5).map(|i| song(&format!("q{i}"))).collect();
    press(&mut app, KeyCode::F(2)).await?;
    press(&mut app, KeyCode::PageDown).await?;
    assert_eq!(app.client_state.read().await.queue_state.selected, Some(1));
    Ok(())
}

#[tokio::test]
#[serial]
async fn library_song_pane_page_keys_follow_the_right_pane_height(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _dir) = local_app(&[]).await;
    {
        let mut cs = app.client_state.write().await;
        cs.artists.songs = (0..30).map(|i| song(&format!("s{i}"))).collect();
        cs.artists.focus = 1;
        cs.artists.selected_song = Some(0);
        cs.layout.content_right = Some(Rect::new(0, 0, 80, 7));
    }
    press(&mut app, KeyCode::PageDown).await?;
    assert_eq!(app.client_state.read().await.artists.selected_song, Some(5));
    press(&mut app, KeyCode::End).await?;
    assert_eq!(
        app.client_state.read().await.artists.selected_song,
        Some(29)
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn library_tree_page_keys_move_by_the_left_pane_height(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _dir) = local_app(&[]).await;
    app.daemon_state.write().await.library.artists = (0..40)
        .map(|i| Artist {
            id: format!("a{i}"),
            name: format!("A{i}"),
            album_count: Some(1),
            cover_art: None,
        })
        .collect();
    press(&mut app, KeyCode::Down).await?;
    assert_eq!(
        app.client_state.read().await.artists.selected_index,
        Some(0)
    );
    press(&mut app, KeyCode::PageDown).await?;
    assert_eq!(
        app.client_state.read().await.artists.selected_index,
        Some(10)
    );
    press(&mut app, KeyCode::End).await?;
    assert_eq!(
        app.client_state.read().await.artists.selected_index,
        Some(39)
    );
    press(&mut app, KeyCode::PageUp).await?;
    assert_eq!(
        app.client_state.read().await.artists.selected_index,
        Some(29)
    );
    press(&mut app, KeyCode::Home).await?;
    assert_eq!(
        app.client_state.read().await.artists.selected_index,
        Some(0)
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn settings_page_keys_jump_to_the_first_and_last_row(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _dir) = local_app(&[]).await;
    press(&mut app, KeyCode::F(6)).await?;
    press(&mut app, KeyCode::End).await?;
    assert_eq!(
        app.client_state.read().await.settings_state.selected,
        SettingsField::Notifications.into()
    );
    press(&mut app, KeyCode::PageUp).await?;
    assert_eq!(
        app.client_state.read().await.settings_state.selected,
        SettingsField::CoverArtSize.into()
    );
    press(&mut app, KeyCode::PageDown).await?;
    assert_eq!(
        app.client_state.read().await.settings_state.selected,
        SettingsField::Notifications.into()
    );
    press(&mut app, KeyCode::Home).await?;
    assert_eq!(
        app.client_state.read().await.settings_state.selected,
        SettingsRow::Section(SettingsSection::Display)
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn server_page_keys_jump_between_fields_without_typing(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _dir) = local_app(&[]).await;
    press(&mut app, KeyCode::F(5)).await?;
    press(&mut app, KeyCode::End).await?;
    {
        let cs = app.client_state.read().await;
        assert_eq!(cs.server_state.selected_field, 4);
        assert!(cs.server_state.base_url.is_empty());
    }
    press(&mut app, KeyCode::Home).await?;
    assert_eq!(app.client_state.read().await.server_state.selected_field, 0);
    Ok(())
}

#[tokio::test]
#[serial]
async fn playlists_and_quick_play_page_keys_stay_in_bounds(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _dir) = local_app(&[]).await;
    app.daemon_state.write().await.library.playlists = (0..25)
        .map(|i| ferrosonic::subsonic::models::Playlist {
            id: format!("p{i}"),
            name: format!("P{i}"),
            owner: None,
            song_count: None,
            duration: None,
            cover_art: None,
            public: None,
            comment: None,
        })
        .collect();
    press(&mut app, KeyCode::F(4)).await?;
    press(&mut app, KeyCode::End).await?;
    assert_eq!(
        app.client_state.read().await.playlists.selected_playlist,
        Some(24)
    );
    press(&mut app, KeyCode::PageDown).await?;
    assert_eq!(
        app.client_state.read().await.playlists.selected_playlist,
        Some(24)
    );
    press(&mut app, KeyCode::Home).await?;
    assert_eq!(
        app.client_state.read().await.playlists.selected_playlist,
        Some(0)
    );

    app.client_state.write().await.songs.focus = 1;
    press(&mut app, KeyCode::F(3)).await?;
    press(&mut app, KeyCode::PageDown).await?;
    assert_eq!(app.client_state.read().await.songs.selected_index, None);
    Ok(())
}

#[tokio::test]
#[serial]
async fn remapped_page_down_replaces_the_default_key() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _dir) = local_app(&[("page_down", "ctrl+d")]).await;
    app.daemon_state.write().await.queue = (0..30).map(|i| song(&format!("q{i}"))).collect();
    press(&mut app, KeyCode::F(2)).await?;
    press(&mut app, KeyCode::PageDown).await?;
    assert_eq!(app.client_state.read().await.queue_state.selected, None);
    let mut ev = KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL);
    ev.kind = KeyEventKind::Press;
    app.handle_key(ev).await?;
    assert_eq!(app.client_state.read().await.queue_state.selected, Some(10));
    Ok(())
}

#[tokio::test]
#[serial]
async fn printable_binding_never_steals_typing_in_a_server_text_field(
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _dir) = local_app(&[("page_down", "x")]).await;
    press(&mut app, KeyCode::F(5)).await?;
    press(&mut app, KeyCode::Char('x')).await?;
    let cs = app.client_state.read().await;
    assert_eq!(cs.server_state.base_url, "x");
    assert_eq!(cs.server_state.selected_field, 0);
    Ok(())
}

fn app_with_recorder(keys: &[(&str, &str)]) -> (App, std::sync::Arc<RecordingClient>) {
    let client = RecordingClient::new();
    (
        App::with_remote_client(client.clone(), config_with(keys)),
        client,
    )
}

#[tokio::test]
#[serial]
async fn remapped_next_sends_next_on_the_new_key_only() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, client) = app_with_recorder(&[("next", "w")]);
    press(&mut app, KeyCode::Char('l')).await?;
    assert!(client.requests().await.is_empty());
    press(&mut app, KeyCode::Char('w')).await?;
    assert!(matches!(client.requests().await[..], [DaemonRequest::Next]));
    Ok(())
}

#[tokio::test]
#[serial]
async fn random_album_key_sends_play_random_album() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, client) = app_with_recorder(&[]);
    press(&mut app, KeyCode::Char('A')).await?;
    assert!(matches!(
        client.requests().await[..],
        [DaemonRequest::PlayRandomAlbum]
    ));
    assert_eq!(
        app.client_state
            .read()
            .await
            .notification
            .as_ref()
            .map(|n| n.message.as_str()),
        Some("Picking a random album...")
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn remapped_page_switch_key_still_switches_page() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _client) = app_with_recorder(&[("page_queue", "f9")]);
    press(&mut app, KeyCode::F(9)).await?;
    assert_eq!(
        app.client_state.read().await.page,
        ferrosonic::app::state::Page::Queue
    );
    press(&mut app, KeyCode::F(2)).await?;
    assert_eq!(
        app.client_state.read().await.page,
        ferrosonic::app::state::Page::Queue,
        "F2 no longer switches, page unchanged"
    );
    Ok(())
}
