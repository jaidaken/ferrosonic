//! Random album (Shift+A) honours the queue filter like every other bulk add.

use ferrosonic::config::Switch;
use ferrosonic::ipc::protocol::DaemonEvent;
use serial_test::serial;
use testkit::TestDaemon;
use tokio::sync::broadcast::Receiver;

type R = Result<(), Box<dyn std::error::Error>>;

async fn set_rules(td: &TestDaemon, rules: &[&str]) {
    let mut s = td.state.write().await;
    s.config.queue_filter = rules.iter().map(ToString::to_string).collect();
    s.config.queue_filter_enabled = Switch::On;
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

async fn notifications(rx: &mut Receiver<DaemonEvent>) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    while let Ok(Ok(ev)) =
        tokio::time::timeout(std::time::Duration::from_millis(300), rx.recv()).await
    {
        if let DaemonEvent::Notification { message, is_error } = ev {
            out.push((message, is_error));
        }
    }
    out
}

#[tokio::test]
#[serial]
async fn random_album_drops_songs_the_filter_matches() -> R {
    let td = TestDaemon::new().await;
    td.fake_subsonic
        .expect_album_list2(&[("alb", "Mixed")])
        .await;
    td.fake_subsonic
        .expect_get_album_rated(
            "alb",
            "Mixed",
            &[("bad", Some(1)), ("good", Some(5)), ("plain", None)],
        )
        .await;
    set_rules(&td, &["rating <= 1"]).await;
    let mut rx = td.core.subscribe();

    td.core.play_random_album().await?;

    assert_eq!(queue_ids(&td).await, ["good", "plain"]);
    let notes = notifications(&mut rx).await;
    assert!(
        notes.contains(&("Queue filter skipped 1 song".to_string(), false)),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|(m, _)| m == "Playing album: Mixed (2 songs)"),
        "{notes:?}"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn random_album_fully_filtered_leaves_the_queue_alone() -> R {
    let td = TestDaemon::new().await;
    td.fake_subsonic
        .expect_album_list2(&[("alb", "Skits")])
        .await;
    td.fake_subsonic
        .expect_get_album_rated("alb", "Skits", &[("a", Some(1)), ("b", Some(1))])
        .await;
    set_rules(&td, &["rating <= 1"]).await;
    td.state.write().await.queue = vec![testkit::song("keep", "Keep")];
    let mut rx = td.core.subscribe();

    td.core.play_random_album().await?;

    assert_eq!(queue_ids(&td).await, ["keep"]);
    let notes = notifications(&mut rx).await;
    assert!(
        notes.contains(&(
            "Queue filter skipped all 2 songs, nothing added".to_string(),
            true
        )),
        "{notes:?}"
    );
    assert!(
        !notes.iter().any(|(m, _)| m.starts_with("Playing album")),
        "{notes:?}"
    );
    Ok(())
}
