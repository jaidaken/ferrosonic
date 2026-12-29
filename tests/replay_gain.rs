//! ReplayGain: settings rows -> `DaemonRequest::SetReplayGain` -> daemon ->
//! mpv properties, and the daemon config mirrored back into the TUI.

use ferrosonic::config::Switch;
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ferrosonic::app::event_pump::run_event_pump;
use ferrosonic::app::settings_rows::SettingsField;
use ferrosonic::app::state::{new_shared_client_state, new_shared_daemon_state};
use ferrosonic::app::App;
use ferrosonic::config::{Config, ReplayGainMode};
use ferrosonic::ipc::client::DaemonClient;
use ferrosonic::ipc::protocol::DaemonRequest;
use ferrosonic::ipc::{DaemonEvent, InProcessClient};
use serde_json::{json, Value};
use serial_test::serial;
use testkit::{render::empty_cover_art_state, RecordingClient, TestDaemon};
use tokio::sync::broadcast;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const MODE_ROW: SettingsField = SettingsField::ReplayGain;
const PREAMP_ROW: SettingsField = SettingsField::ReplayGainPreamp;

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

async fn app_on(
    client: Arc<dyn DaemonClient>,
    row: SettingsField,
) -> Result<App, ferrosonic::error::Error> {
    let mut config = Config::new();
    config.daemon = Switch::Off;
    let mut app = App::with_remote_client(client, config);
    app.handle_key(key(KeyCode::F(6))).await?;
    app.client_state.write().await.settings_state.selected = row.into();
    Ok(app)
}

fn has_set_property(cmds: &[Vec<Value>], prop: &str, value: &Value) -> bool {
    cmds.iter()
        .any(|c| c.len() == 3 && c[0] == "set_property" && c[1] == prop && &c[2] == value)
}

#[tokio::test]
#[serial]
async fn mode_row_cycles_and_sends_the_request() -> TestResult {
    let tempdir = testkit::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let client = RecordingClient::new();
    let mut app = app_on(client.clone(), MODE_ROW).await?;

    app.handle_key(key(KeyCode::Right)).await?;
    app.handle_key(key(KeyCode::Left)).await?;
    app.handle_key(key(KeyCode::Left)).await?;

    let modes: Vec<_> = client
        .requests()
        .await
        .into_iter()
        .filter_map(|r| match r {
            DaemonRequest::SetReplayGain { mode, preamp_db } => Some((mode, preamp_db)),
            _ => None,
        })
        .collect();
    assert_eq!(
        modes,
        [
            (ReplayGainMode::Track, 0),
            (ReplayGainMode::Off, 0),
            (ReplayGainMode::Album, 0)
        ]
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn preamp_row_steps_by_one_db_and_stops_at_the_range_ends() -> TestResult {
    let tempdir = testkit::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let client = RecordingClient::new();
    let mut app = app_on(client.clone(), PREAMP_ROW).await?;

    app.handle_key(key(KeyCode::Right)).await?;
    app.handle_key(key(KeyCode::Left)).await?;
    app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(
        app.client_state
            .read()
            .await
            .settings_state
            .replay_gain_preamp,
        -1
    );
    assert_eq!(client.requests().await.len(), 3);

    app.client_state
        .write()
        .await
        .settings_state
        .replay_gain_preamp = 15;
    app.handle_key(key(KeyCode::Right)).await?;
    app.client_state
        .write()
        .await
        .settings_state
        .replay_gain_preamp = -15;
    app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(
        client.requests().await.len(),
        3,
        "a press past either end changes nothing and sends nothing"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn settings_rows_reach_mpv_and_the_saved_config() -> TestResult {
    let td = TestDaemon::new().await;
    let client: Arc<dyn DaemonClient> = Arc::new(InProcessClient::new(td.core.clone()));
    let mut app = app_on(client, MODE_ROW).await?;

    app.handle_key(key(KeyCode::Right)).await?;
    assert!(
        td.fake_mpv
            .wait_for(2000, |c| has_set_property(c, "replaygain", &json!("track")))
            .await,
        "mode change must set mpv replaygain=track: {:?}",
        td.fake_mpv.commands().await
    );

    app.client_state.write().await.settings_state.selected = PREAMP_ROW.into();
    app.handle_key(key(KeyCode::Right)).await?;
    app.handle_key(key(KeyCode::Right)).await?;
    assert!(
        td.fake_mpv
            .wait_for(2000, |c| has_set_property(
                c,
                "replaygain-preamp",
                &json!(2.0)
            ))
            .await,
        "preamp change must set mpv replaygain-preamp=2: {:?}",
        td.fake_mpv.commands().await
    );
    let cmds = td.fake_mpv.commands().await;
    assert!(
        has_set_property(&cmds, "replaygain-clip", &json!(false)),
        "clipping stays prevented: {cmds:?}"
    );

    let s = td.state.read().await;
    assert_eq!(s.config.replay_gain, ReplayGainMode::Track);
    assert_eq!(s.config.replay_gain_preamp, 2);
    Ok(())
}

#[tokio::test]
#[serial]
async fn daemon_clamps_an_out_of_range_preamp() -> TestResult {
    let td = TestDaemon::new().await;
    td.core.set_replay_gain(ReplayGainMode::Album, 99).await?;
    assert_eq!(td.state.read().await.config.replay_gain_preamp, 15);
    assert!(
        td.fake_mpv
            .wait_for(2000, |c| {
                has_set_property(c, "replaygain", &json!("album"))
                    && has_set_property(c, "replaygain-preamp", &json!(15.0))
            })
            .await,
        "mpv must get the clamped preamp: {:?}",
        td.fake_mpv.commands().await
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn off_sends_replaygain_no_to_a_running_mpv() -> TestResult {
    let td = TestDaemon::new().await;
    td.core.set_replay_gain(ReplayGainMode::Track, 0).await?;
    td.core.set_replay_gain(ReplayGainMode::Off, 0).await?;
    assert!(
        td.fake_mpv
            .wait_for(2000, |c| has_set_property(c, "replaygain", &json!("no")))
            .await,
        "turning it off must reach mpv: {:?}",
        td.fake_mpv.commands().await
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn config_changed_event_updates_the_settings_rows() -> TestResult {
    let td = TestDaemon::new().await;
    let client: Arc<dyn DaemonClient> = Arc::new(InProcessClient::new(td.core.clone()));
    let cs = new_shared_client_state(&Config::new());
    let (tx, rx) = broadcast::channel(8);
    let pump = tokio::spawn(run_event_pump(
        client,
        new_shared_daemon_state(Config::new()),
        cs.clone(),
        empty_cover_art_state(),
        rx,
    ));

    let cfg = Config {
        replay_gain: ReplayGainMode::Album,
        replay_gain_preamp: -3,
        ..Config::new()
    };
    tx.send(DaemonEvent::ConfigChanged(Box::new(cfg)))?;

    let mut seen = (ReplayGainMode::Off, 0);
    for _ in 0..200 {
        let s = &cs.read().await.settings_state;
        seen = (s.replay_gain, s.replay_gain_preamp);
        if seen.0 == ReplayGainMode::Album {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(seen, (ReplayGainMode::Album, -3));
    drop(tx);
    let _ = tokio::time::timeout(Duration::from_secs(5), pump).await;
    Ok(())
}
