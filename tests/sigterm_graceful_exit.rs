//! Real-process SIGTERM and SIGINT delivery to the daemon.

use ferrosonic::io_util::atomic_write_bytes;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;

/// A child that never outlives its test.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start a daemon, send `signal` once it listens, and return how it exits.
async fn exit_after(signal: libc::c_int) -> Option<ExitStatus> {
    let config_dir = testkit::tempdir();
    let runtime_dir = testkit::tempdir();
    let socket_dir = runtime_dir.path().join("ferrosonic");
    std::fs::create_dir_all(&socket_dir).unwrap();
    let socket_path = socket_dir.join("ferrosonicd.sock");
    atomic_write_bytes(
        &config_dir.path().join("config.toml"),
        "BaseURL = \"\"\nUsername = \"x\"\nPassword = \"x\"\nDaemon = true\n".as_bytes(),
    )
    .unwrap();

    let mut daemon = Reaped(
        Command::new(assert_cmd::cargo::cargo_bin("ferrosonic"))
            .arg("--daemon")
            .env("FERROSONIC_CONFIG_DIR", config_dir.path())
            .env("XDG_RUNTIME_DIR", runtime_dir.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn ferrosonicd"),
    );
    for _ in 0..50 {
        if socket_path.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(socket_path.exists(), "daemon failed to bind socket");

    let sent = unsafe { libc::kill(daemon.0.id() as i32, signal) };
    assert_eq!(sent, 0, "libc::kill failed");
    for _ in 0..100 {
        if let Some(status) = daemon.0.try_wait().unwrap() {
            return Some(status);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

#[tokio::test]
async fn ferrosonicd_exits_cleanly_on_sigterm() {
    let status = exit_after(libc::SIGTERM).await;
    let status = status.expect("no exit within 5 s; signal handler likely not registered");
    assert!(status.code().is_some(), "abnormal termination: {status:?}");
}

#[tokio::test]
async fn ferrosonicd_exits_cleanly_on_sigint() {
    let status = exit_after(libc::SIGINT).await;
    let status = status.expect("no exit within 5 s; signal handler likely not registered");
    assert!(status.code().is_some(), "abnormal termination: {status:?}");
}
