//! A server save never blocks playback, and leaves nothing behind when it fails.

mod common;

use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use common::TestDaemon;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ferrosonic::app::state::Page;
use ferrosonic::app::App;
use ferrosonic::config::Config;
use ferrosonic::io_util::atomic_write_bytes;
use ferrosonic::ipc::client::DaemonClient;
use ferrosonic::ipc::frame::{read_frame, write_frame, Frame};
use ferrosonic::ipc::protocol::{DaemonEvent, DaemonRequest, DaemonResponse, IpcError};
use ferrosonic::ipc::server::serve;
use ferrosonic::secret::Secret;
use ferrosonic::secret_store::{install_test_store, KeyStore, KeyStoreResult};
use serial_test::serial;
use tokio::net::UnixStream;

type R = Result<(), Box<dyn std::error::Error>>;

/// A locked keychain: `set` waits until the test unlocks it.
struct LockedStore(Mutex<mpsc::Receiver<()>>);

impl KeyStore for LockedStore {
    fn get(&self, _: &str) -> KeyStoreResult<Option<Secret>> {
        Ok(None)
    }
    fn set(&self, _: &str, _: &Secret) -> KeyStoreResult<()> {
        let _ = self.0.lock().unwrap().recv_timeout(Duration::from_secs(20));
        Ok(())
    }
    fn delete(&self, _: &str) -> KeyStoreResult<()> {
        Ok(())
    }
}

#[tokio::test]
#[serial]
async fn playback_control_works_while_the_keychain_waits() -> R {
    let td = TestDaemon::new().await;
    let (unlock, wait) = mpsc::channel();
    install_test_store(Arc::new(LockedStore(Mutex::new(wait))));
    let path = td.config_dir.path().join("save.sock");
    let (core, at) = (td.core.clone(), path.clone());
    let server = tokio::spawn(async move { serve(core, &at).await });
    let mut stream = loop {
        if let Ok(s) = UnixStream::connect(&path).await {
            break s;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let save = DaemonRequest::UpdateServerConfig {
        base_url: td.fake_subsonic.url(),
        username: "new-user".into(),
        password: "pw".into(),
    };
    for (id, req) in [(1, save), (2, DaemonRequest::SetVolume(33))] {
        write_frame(&mut stream, &Frame::Request { id, req }).await?;
    }
    let mut order = Vec::new();
    while order.len() < 2 {
        let frame =
            tokio::time::timeout(Duration::from_secs(10), read_frame(&mut stream)).await??;
        if let Frame::Response { id, payload } = frame {
            assert!(payload.is_ok(), "{id}: {payload:?}");
            order.push(id);
            if id == 2 {
                unlock.send(())?;
            }
        }
    }
    assert_eq!(order, [2, 1]);
    let state = td.state.read().await;
    assert_eq!(state.config.username, "new-user");
    assert_eq!(state.config.volume, 33, "the save keeps the newer volume");
    drop(state);
    server.abort();
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_failed_save_puts_the_password_file_back() -> R {
    let td = TestDaemon::new().await;
    let existing = td.config_dir.path().join("pw");
    let absent = td.config_dir.path().join("no-pw");
    atomic_write_bytes(&existing, b"old\nnote\n")?;
    // A config directory below a plain file makes every save fail.
    std::env::set_var("FERROSONIC_CONFIG_DIR", existing.join("sub"));
    for path in [&existing, &absent] {
        td.state.write().await.config.password_file = Some(path.to_string_lossy().into_owned());
        let saved = td
            .core
            .update_server_config(&td.fake_subsonic.url(), "u", &"new".into())
            .await;
        assert!(saved.is_err());
    }
    assert_eq!(std::fs::read(&existing)?, b"old\nnote\n");
    assert!(!absent.exists());
    Ok(())
}

/// Never answers.
struct SilentClient(tokio::sync::broadcast::Sender<DaemonEvent>);

#[async_trait::async_trait]
impl DaemonClient for SilentClient {
    async fn request(&self, _: DaemonRequest) -> Result<DaemonResponse, IpcError> {
        std::future::pending().await
    }
    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<DaemonEvent> {
        self.0.subscribe()
    }
}

#[tokio::test]
#[serial]
async fn a_slow_server_save_gives_the_keys_back() -> R {
    let _dir = common::tempdir();
    let client = SilentClient(tokio::sync::broadcast::channel(4).0);
    let mut app = App::with_remote_client(Arc::new(client), Config::new());
    {
        let mut cs = app.client_state.write().await;
        cs.page = Page::Server;
        cs.server_state.base_url = "http://127.0.0.1:9".into();
        cs.server_state.username = "u".into();
        cs.server_state.password = "p".into();
        cs.server_state.selected_field = 4;
    }
    let enter = Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    tokio::time::timeout(Duration::from_secs(8), app.handle_event(enter)).await??;
    let cs = app.client_state.read().await;
    assert_eq!(cs.server_state.status.as_deref(), Some("Saving..."));
    Ok(())
}
