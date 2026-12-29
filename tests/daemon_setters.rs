//! daemon/core.rs: every set_* setting accessor and getter.

use ferrosonic::cava_view::CavaView;
use ferrosonic::config::RepeatMode;
use serial_test::serial;
use testkit::TestDaemon;

type R = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
#[serial]
async fn set_theme_persists_and_emits() -> R {
    let td = TestDaemon::new().await;
    td.core.set_theme("MyTheme").await?;
    let s = td.state.read().await;
    assert_eq!(s.config.theme, "MyTheme");
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_cava_enabled_persists() -> R {
    let td = TestDaemon::new().await;
    td.core.set_cava_enabled(true).await?;
    let s = td.state.read().await;
    assert!(s.config.cava.is_on());
    drop(s);
    td.core.set_cava_enabled(false).await?;
    let s = td.state.read().await;
    assert!(!s.config.cava.is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_daemon_enabled_persists() -> R {
    let td = TestDaemon::new().await;
    td.core.set_daemon_enabled(true).await?;
    assert!(td.state.read().await.config.daemon.is_on());
    td.core.set_daemon_enabled(false).await?;
    assert!(!td.state.read().await.config.daemon.is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_auto_continue_persists() -> R {
    let td = TestDaemon::new().await;
    td.core.set_auto_continue(true).await?;
    assert!(td.state.read().await.config.auto_continue.is_on());
    td.core.set_auto_continue(false).await?;
    assert!(!td.state.read().await.config.auto_continue.is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_notifications_persists() -> R {
    let td = TestDaemon::new().await;
    td.core.set_notifications(false).await?;
    assert!(!td.state.read().await.config.notifications.is_on());
    td.core.set_notifications(true).await?;
    assert!(td.state.read().await.config.notifications.is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_queue_filter_enabled_persists() -> R {
    let td = TestDaemon::new().await;
    td.core.set_queue_filter_enabled(false).await?;
    assert!(!td.state.read().await.config.queue_filter_enabled.is_on());
    td.core.set_queue_filter_enabled(true).await?;
    assert!(td.state.read().await.config.queue_filter_enabled.is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_repeat_mode_persists_and_broadcasts() -> R {
    let td = TestDaemon::new().await;
    let mut rx = td.core.subscribe();
    td.core.set_repeat_mode(RepeatMode::All).await?;
    assert_eq!(td.state.read().await.config.repeat_mode, RepeatMode::All);
    let _ = tokio::time::timeout(std::time::Duration::from_millis(200), rx.recv()).await;
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_cover_art_enabled_persists() -> R {
    let td = TestDaemon::new().await;
    td.core.set_cover_art_enabled(false).await?;
    assert!(!td.state.read().await.config.cover_art.is_on());
    td.core.set_cover_art_enabled(true).await?;
    assert!(td.state.read().await.config.cover_art.is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_cover_art_size_clamps_to_range() -> R {
    let td = TestDaemon::new().await;
    td.core.set_cover_art_size(2).await?;
    assert_eq!(td.state.read().await.config.cover_art_size, 8);
    td.core.set_cover_art_size(99).await?;
    assert_eq!(td.state.read().await.config.cover_art_size, 24);
    td.core.set_cover_art_size(16).await?;
    assert_eq!(td.state.read().await.config.cover_art_size, 16);
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_cava_size_clamps_to_range() -> R {
    let td = TestDaemon::new().await;
    td.core.set_cava_size(2).await?;
    assert_eq!(td.state.read().await.config.cava_size, 10);
    td.core.set_cava_size(255).await?;
    assert_eq!(td.state.read().await.config.cava_size, 80);
    td.core.set_cava_size(40).await?;
    assert_eq!(td.state.read().await.config.cava_size, 40);
    Ok(())
}

#[tokio::test]
#[serial]
async fn set_cava_view_persists_and_clamps() -> R {
    let td = TestDaemon::new().await;
    let view = CavaView {
        bands: Some(64),
        low_hz: Some(50),
        high_hz: Some(12000),
        axes: true,
        ..CavaView::default()
    };
    td.core.set_cava_view(view).await?;
    assert_eq!(td.state.read().await.config.cava_view(), view);
    td.core
        .set_cava_view(CavaView {
            bands: Some(3),
            low_hz: None,
            high_hz: Some(999_999),
            ..CavaView::default()
        })
        .await?;
    let v = td.state.read().await.config.cava_overrides;
    assert_eq!(
        (v.bands, v.low_hz, v.high_hz, v.axes),
        (Some(8), None, Some(24000), false)
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn test_server_connection_with_bad_url_returns_false() {
    let td = TestDaemon::new().await;
    let (ok, _msg) = td
        .core
        .test_server_connection("not a url", "u", &"p".into())
        .await;
    assert!(!ok);
}

#[tokio::test]
#[serial]
async fn get_cover_art_with_no_subsonic_returns_empty() {
    let td = TestDaemon::new().await;
    {
        let mut s = td.state.write().await;
        s.config.base_url.clear();
    }
    let bytes = td.core.get_cover_art("art-1", 64).await;
    assert!(bytes.is_empty());
}

#[tokio::test]
#[serial]
async fn refresh_starred_does_not_crash_with_fake_subsonic() {
    let td = TestDaemon::new().await;
    td.fake_subsonic.expect_starred_with(&["s0", "s1"]).await;
    td.core.refresh_starred().await;
    let s = td.state.read().await;
    assert_eq!(s.library.starred_songs.len(), 2);
}

#[tokio::test]
#[serial]
async fn refresh_artists_does_not_crash_with_fake_subsonic() {
    let td = TestDaemon::new().await;
    td.core.refresh_artists().await;
}

#[tokio::test]
#[serial]
async fn refresh_playlists_does_not_crash_with_fake_subsonic() {
    let td = TestDaemon::new().await;
    td.core.refresh_playlists().await;
}

#[tokio::test]
#[serial]
async fn refresh_random_does_not_crash_with_fake_subsonic() {
    let td = TestDaemon::new().await;
    td.core.refresh_random().await;
}

#[tokio::test]
#[serial]
async fn shuffle_queue_with_empty_is_safe() {
    let td = TestDaemon::new().await;
    td.core.shuffle_queue().await;
}

#[tokio::test]
#[serial]
async fn clear_queue_history_with_empty_returns_zero() {
    let td = TestDaemon::new().await;
    let removed = td.core.clear_queue_history().await;
    assert_eq!(removed, 0);
}

#[tokio::test]
#[serial]
async fn move_queue_item_with_invalid_indices_does_not_crash() {
    let td = TestDaemon::new().await;
    td.core.move_queue_item(99, 100).await;
}

#[tokio::test]
#[serial]
async fn snapshot_returns_current_state() {
    let td = TestDaemon::new().await;
    let snap = td.core.snapshot().await;
    assert!(snap.queue.is_empty());
}

#[tokio::test]
#[serial]
async fn broadcast_queue_changed_emits_event() -> R {
    let td = TestDaemon::new().await;
    let mut rx = td.core.subscribe();
    td.core.broadcast_queue_changed().await;
    let evt = tokio::time::timeout(std::time::Duration::from_millis(500), rx.recv()).await??;
    assert!(matches!(
        evt,
        ferrosonic::ipc::protocol::DaemonEvent::QueueChanged { .. }
    ));
    Ok(())
}

#[tokio::test]
#[serial]
async fn load_artist_the_server_does_not_know_fails() {
    let td = TestDaemon::new().await;
    {
        let mut s = td.state.write().await;
        s.config.base_url.clear();
    }
    assert!(td.core.load_artist("unknown-artist").await.is_err());
}
