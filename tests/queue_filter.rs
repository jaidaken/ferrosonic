//! Queue filter (GitHub issue #7): config shape, bulk-add dropping, single-pick bypass, auto-continue, notification.

mod common;

use common::{song, songs, TestDaemon};
use ferrosonic::config::Config;
use ferrosonic::ipc::client::{DaemonClient, InProcessClient};
use ferrosonic::ipc::protocol::{DaemonEvent, DaemonRequest, EnqueueMode};
use ferrosonic::subsonic::models::Child;
use serial_test::serial;
use tokio::sync::broadcast::Receiver;

fn rated(id: &str, rating: Option<u8>) -> Child {
    let mut s = song(id, id);
    s.user_rating = rating;
    s
}

async fn set_rules(td: &TestDaemon, rules: &[&str]) {
    let mut s = td.state.write().await;
    s.config.queue_filter = rules.iter().map(ToString::to_string).collect();
    s.config.queue_filter_enabled = true;
}

async fn queue_ids(td: &TestDaemon) -> Vec<String> {
    td.state
        .read()
        .await
        .queue
        .iter()
        .map(|s| s.id.clone())
        .collect()
}

async fn next_notification(rx: &mut Receiver<DaemonEvent>) -> Option<(String, bool)> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Ok(DaemonEvent::Notification { message, is_error })) => {
                return Some((message, is_error));
            }
            Ok(Ok(_)) => {}
            _ => return None,
        }
    }
}

fn mixed() -> Vec<Child> {
    vec![
        rated("bad1", Some(1)),
        rated("good", Some(5)),
        rated("unrated", None),
        rated("bad2", Some(1)),
    ]
}

fn write_cfg(dir: &std::path::Path, body: &str) -> Config {
    let p = dir.join("config.toml");
    ferrosonic::io_util::atomic_write_bytes(&p, body.as_bytes()).unwrap();
    Config::load_from_file(&p).unwrap()
}

#[test]
fn config_defaults_to_no_rules_and_enabled() {
    let c = Config::new();
    assert!(c.queue_filter.is_empty());
    assert!(c.queue_filter_enabled);
    assert!(c.queue_rules().is_empty());
}

#[test]
fn config_loads_rules_and_skips_unparsable_ones() {
    let dir = tempfile::tempdir().unwrap();
    let c = write_cfg(
        dir.path(),
        "QueueFilter = [\"rating <= 1\", \"nonsense\", \"genre = Podcast\"]\n",
    );
    assert_eq!(c.queue_filter.len(), 3);
    assert_eq!(c.queue_rules().len(), 2);
}

#[test]
fn config_switch_off_keeps_rules_but_yields_none() {
    let dir = tempfile::tempdir().unwrap();
    let c = write_cfg(
        dir.path(),
        "QueueFilterEnabled = false\nQueueFilter = [\"rating <= 1\"]\n",
    );
    assert_eq!(c.queue_filter, vec!["rating <= 1".to_string()]);
    assert!(c.queue_rules().is_empty());
}

#[test]
fn config_save_round_trips_rules_including_unparsable() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Config::new();
    c.base_url = "https://x".into();
    c.queue_filter = vec!["rating <= 1".into(), "typo here".into()];
    let p = dir.path().join("c.toml");
    c.save_to_file(&p).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("QueueFilter = ["), "{text}");
    let back = Config::load_from_file(&p).unwrap();
    assert_eq!(back.queue_filter, c.queue_filter);
    assert!(back.queue_filter_enabled);
}

#[tokio::test]
#[serial]
async fn append_drops_matching_songs_and_reports_count() {
    let td = TestDaemon::new().await;
    set_rules(&td, &["rating <= 1"]).await;
    let mut rx = td.core.subscribe();
    let client = InProcessClient::new(td.core.clone());
    client
        .request(DaemonRequest::EnqueueSongs {
            songs: mixed(),
            mode: EnqueueMode::Append,
        })
        .await
        .unwrap();
    assert_eq!(queue_ids(&td).await, ["good", "unrated"]);
    assert_eq!(
        next_notification(&mut rx).await,
        Some(("Queue filter skipped 2 songs".to_string(), false))
    );
}

#[tokio::test]
#[serial]
async fn insert_after_drops_matching_songs() {
    let td = TestDaemon::new().await;
    set_rules(&td, &["rating = 1"]).await;
    {
        let mut s = td.state.write().await;
        s.queue = vec![song("head", "Head"), song("tail", "Tail")];
    }
    let client = InProcessClient::new(td.core.clone());
    client
        .request(DaemonRequest::EnqueueSongs {
            songs: mixed(),
            mode: EnqueueMode::InsertAfter(0),
        })
        .await
        .unwrap();
    assert_eq!(queue_ids(&td).await, ["head", "good", "unrated", "tail"]);
}

#[tokio::test]
#[serial]
async fn single_song_add_bypasses_the_filter() {
    let td = TestDaemon::new().await;
    set_rules(&td, &["rating <= 1"]).await;
    let mut rx = td.core.subscribe();
    let client = InProcessClient::new(td.core.clone());
    client
        .request(DaemonRequest::EnqueueSongs {
            songs: vec![rated("only", Some(1))],
            mode: EnqueueMode::Append,
        })
        .await
        .unwrap();
    assert_eq!(queue_ids(&td).await, ["only"]);
    assert_eq!(next_notification(&mut rx).await, None);
}

#[tokio::test]
#[serial]
async fn replace_drops_matches_and_start_follows_first_survivor() {
    let td = TestDaemon::new().await;
    td.fake_subsonic.expect_ping().await;
    td.fake_subsonic
        .expect_stream_for("good", vec![0u8; 4096])
        .await;
    set_rules(&td, &["rating <= 1"]).await;
    let client = InProcessClient::new(td.core.clone());
    client
        .request(DaemonRequest::EnqueueSongs {
            songs: mixed(),
            mode: EnqueueMode::Replace { play_from: Some(0) },
        })
        .await
        .unwrap();
    assert_eq!(queue_ids(&td).await, ["good", "unrated"]);
    let s = td.state.read().await;
    assert_eq!(s.queue_position, Some(0));
    assert_eq!(
        s.now_playing.song.as_ref().map(|x| x.id.as_str()),
        Some("good")
    );
}

#[tokio::test]
#[serial]
async fn play_picked_keeps_the_chosen_song_and_filters_the_rest() {
    let td = TestDaemon::new().await;
    td.fake_subsonic.expect_ping().await;
    td.fake_subsonic
        .expect_stream_for("bad2", vec![0u8; 4096])
        .await;
    set_rules(&td, &["rating <= 1"]).await;
    let client = InProcessClient::new(td.core.clone());
    client
        .request(DaemonRequest::EnqueueSongs {
            songs: mixed(),
            mode: EnqueueMode::PlayPicked(3),
        })
        .await
        .unwrap();
    assert_eq!(queue_ids(&td).await, ["good", "unrated", "bad2"]);
    let s = td.state.read().await;
    assert_eq!(s.queue_position, Some(2));
    assert_eq!(
        s.now_playing.song.as_ref().map(|x| x.id.as_str()),
        Some("bad2")
    );
}

#[tokio::test]
#[serial]
async fn replace_with_everything_filtered_leaves_queue_and_warns() {
    let td = TestDaemon::new().await;
    set_rules(&td, &["rating <= 1"]).await;
    {
        let mut s = td.state.write().await;
        s.queue = vec![song("keep", "Keep")];
    }
    let mut rx = td.core.subscribe();
    let client = InProcessClient::new(td.core.clone());
    client
        .request(DaemonRequest::EnqueueSongs {
            songs: vec![rated("a", Some(1)), rated("b", Some(1))],
            mode: EnqueueMode::Replace { play_from: Some(0) },
        })
        .await
        .unwrap();
    assert_eq!(queue_ids(&td).await, ["keep"]);
    assert_eq!(
        next_notification(&mut rx).await,
        Some((
            "Queue filter skipped all 2 songs, nothing added".to_string(),
            true
        ))
    );
}

#[tokio::test]
#[serial]
async fn disabled_switch_lets_everything_through() {
    let td = TestDaemon::new().await;
    set_rules(&td, &["rating <= 1"]).await;
    td.state.write().await.config.queue_filter_enabled = false;
    let client = InProcessClient::new(td.core.clone());
    client
        .request(DaemonRequest::EnqueueSongs {
            songs: mixed(),
            mode: EnqueueMode::Append,
        })
        .await
        .unwrap();
    assert_eq!(queue_ids(&td).await.len(), 4);
}

#[tokio::test]
#[serial]
async fn no_rules_leaves_bulk_add_untouched() {
    let td = TestDaemon::new().await;
    let client = InProcessClient::new(td.core.clone());
    client
        .request(DaemonRequest::EnqueueSongs {
            songs: songs("s", 5),
            mode: EnqueueMode::Append,
        })
        .await
        .unwrap();
    assert_eq!(queue_ids(&td).await.len(), 5);
}

#[tokio::test]
#[serial]
async fn auto_continue_skips_matching_songs_and_reports() {
    let td = TestDaemon::new().await;
    td.fake_subsonic
        .expect_random_rated(&[("r1", Some(1)), ("r5", Some(5)), ("r0", None)])
        .await;
    set_rules(&td, &["rating <= 1"]).await;
    {
        let mut s = td.state.write().await;
        s.queue = vec![song("last", "Last")];
        s.queue_position = Some(0);
        s.config.auto_continue = true;
    }
    let mut rx = td.core.subscribe();
    let _ = td.core.advance_auto().await;
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if td.state.read().await.queue.len() > 1 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("auto-continue did not extend queue");
    assert_eq!(queue_ids(&td).await, ["last", "r5", "r0"]);
    assert_eq!(
        next_notification(&mut rx).await,
        Some((
            "Auto-continue: Queue filter skipped 1 song".to_string(),
            false
        ))
    );
}

#[tokio::test]
#[serial]
async fn auto_continue_with_everything_filtered_stops_with_error() {
    let td = TestDaemon::new().await;
    td.fake_subsonic
        .expect_random_rated(&[("r1", Some(1)), ("r2", Some(1))])
        .await;
    set_rules(&td, &["rating <= 1"]).await;
    {
        let mut s = td.state.write().await;
        s.queue = vec![song("last", "Last")];
        s.queue_position = Some(0);
        s.config.auto_continue = true;
    }
    let mut rx = td.core.subscribe();
    let _ = td.core.advance_auto().await;
    let (msg, is_error) = next_notification(&mut rx).await.expect("notification");
    assert!(is_error);
    assert!(msg.contains("queue filter skipped all"), "{msg}");
    assert_eq!(queue_ids(&td).await, ["last"]);
}

#[tokio::test]
#[serial]
async fn shuffle_library_filters_the_queue_but_not_the_random_page() {
    let td = TestDaemon::new().await;
    td.fake_subsonic.expect_ping().await;
    td.fake_subsonic
        .expect_random_rated(&[("r1", Some(1)), ("r5", Some(5)), ("r0", None)])
        .await;
    td.fake_subsonic
        .expect_stream_for("r5", vec![0u8; 4096])
        .await;
    set_rules(&td, &["rating <= 1"]).await;
    let _ = td.core.shuffle_library().await;
    assert_eq!(queue_ids(&td).await, ["r5", "r0"]);
    assert_eq!(td.state.read().await.library.random_songs.len(), 3);
}
