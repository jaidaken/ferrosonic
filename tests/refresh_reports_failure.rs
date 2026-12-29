//! A refresh the music server refuses is not reported as done.

mod common;

use std::sync::Arc;

use common::TestDaemon;
use ferrosonic::app::App;
use ferrosonic::config::Config;
use ferrosonic::ipc::client::{DaemonClient, InProcessClient};
use ferrosonic::ipc::protocol::{DaemonEvent, DaemonRequest, DaemonResponse};
use serial_test::serial;

#[tokio::test]
#[serial]
async fn each_refresh_says_when_the_server_failed() {
    let td = TestDaemon::new().await;
    for endpoint in [
        "getStarred2",
        "getRandomSongs",
        "getArtists",
        "getPlaylists",
        "getInternetRadioStations",
    ] {
        td.fake_subsonic.expect_http_status(endpoint, 500).await;
    }
    let client = InProcessClient::new(td.core.clone());
    for req in [
        DaemonRequest::RefreshStarred,
        DaemonRequest::RefreshRandom,
        DaemonRequest::RefreshArtists,
        DaemonRequest::RefreshPlaylists,
        DaemonRequest::RefreshRadioStations,
    ] {
        let mut events = client.subscribe();
        let name = format!("{req:?}");
        let reply = client.request(req).await;
        assert!(
            matches!(reply, Ok(DaemonResponse::NotRefreshed)),
            "{name}: {reply:?}"
        );
        let mut told = false;
        while let Ok(event) = events.try_recv() {
            told |= matches!(event, DaemonEvent::Notification { is_error: true, .. });
        }
        assert!(told, "{name} shows no error");
    }
    let mut app = App::with_remote_client(Arc::new(client), Config::new());
    assert!(!app.load_initial_data().await, "no \"Data refreshed\"");
}
