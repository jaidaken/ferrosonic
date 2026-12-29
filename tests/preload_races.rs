//! Queue and repeat changes that meet a gapless track change.

mod common;

use common::{songs, TestDaemon};
use ferrosonic::config::RepeatMode;
use ferrosonic::daemon::state::PlaybackState;
use serde_json::Value;
use serial_test::serial;

async fn playing(td: &TestDaemon, pos: usize, mode: RepeatMode) {
    let mut s = td.state.write().await;
    s.queue = songs("t", 4);
    s.queue_position = Some(pos);
    s.config.repeat_mode = mode;
    s.now_playing.state = PlaybackState::Playing;
    drop(s);
    td.fake_mpv.set_playlist(vec!["current".into()]).await;
}

async fn appended(td: &TestDaemon) -> Vec<String> {
    td.fake_mpv
        .commands()
        .await
        .iter()
        .filter(|c| c.get(2).and_then(Value::as_str) == Some("append"))
        .filter_map(|c| c.get(1).and_then(Value::as_str).map(String::from))
        .collect()
}

#[tokio::test]
#[serial]
async fn a_repeat_change_after_the_track_change_names_the_playing_song() {
    let td = TestDaemon::new().await;
    playing(&td, 0, RepeatMode::Off).await;
    td.core.preload_next_track(0).await;
    // mpv moved on to t-1; the tick has not seen it yet.
    td.fake_mpv.set_playlist_pos(1).await;
    td.core.set_repeat_mode(RepeatMode::One).await.unwrap();

    td.core.try_gapless_advance_for_test().await;

    let s = td.state.read().await;
    assert_eq!(s.queue_position, Some(1), "mpv plays t-1, not t-0 again");
}

#[tokio::test]
#[serial]
async fn the_track_cannot_change_while_a_repeat_change_updates_the_preload() {
    let td = TestDaemon::new().await;
    playing(&td, 3, RepeatMode::Off).await;
    let mpv = td.core.mpv.lock().await;
    let core = td.core.clone();
    let change = tokio::spawn(async move { core.set_repeat_mode(RepeatMode::All).await });
    let held = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while td.state.read().await.config.repeat_mode != RepeatMode::All
            || td.state.try_write().is_ok()
        {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(held.is_ok(), "the queue is free to move under the preload");
    drop(mpv);
    change.await.unwrap().unwrap();

    let ids = appended(&td).await;
    assert_eq!(ids.len(), 1, "{ids:?}");
    assert!(ids[0].contains("id=t-0"), "All wraps to t-0: {ids:?}");
}

#[tokio::test]
#[serial]
async fn a_preload_for_a_track_no_longer_current_is_dropped() {
    let td = TestDaemon::new().await;
    playing(&td, 2, RepeatMode::Off).await;
    td.core.preload_next_track(0).await;
    assert!(appended(&td).await.is_empty());
}
