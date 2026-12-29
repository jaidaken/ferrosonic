//! `--config FILE` reaches the daemon and its saves; a broken config stops the start.

mod common;

use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use ferrosonic::io_util::atomic_write_bytes;
use ferrosonic::ipc::path::{socket_path, wait_for_socket};
use ferrosonic::ipc::{DaemonClient, DaemonRequest, DaemonResponse, SocketClient};
use serial_test::serial;

type R = Result<(), Box<dyn std::error::Error>>;

fn start(dir: &Path, args: &[&str]) -> std::io::Result<Output> {
    Command::new(assert_cmd::cargo::cargo_bin("ferrosonic"))
        .env("FERROSONIC_CONFIG_DIR", dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("PATH", "/nonexistent")
        .args(args)
        .output()
}

#[test]
#[serial]
fn a_broken_config_stops_the_start_and_names_the_line() -> R {
    let dir = common::tempdir();
    let path = dir.path().join("config.toml");
    atomic_write_bytes(&path, b"Theme = \"Nord\"\nPassword = \"hunter2\n")?;
    let out = start(dir.path(), &["--standalone"])?;
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        err.contains("config.toml") && err.contains("line 2"),
        "{err}"
    );
    let log = std::fs::read_to_string(dir.path().join("ferrosonic.log"))?;
    assert!(log.contains("line 2"), "{log}");
    assert!(
        !err.contains("hunter2") && !log.contains("hunter2"),
        "{err}{log}"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn the_daemon_uses_and_saves_the_chosen_file() -> R {
    let dir = common::tempdir();
    let chosen = dir.path().join("custom.toml");
    let other = dir.path().join("other.toml");
    atomic_write_bytes(&chosen, b"Theme = \"Nord\"\n")?;
    atomic_write_bytes(&other, b"Theme = \"Nord\"\n")?;
    std::env::set_var("FERROSONIC_CONFIG_DIR", dir.path());
    std::env::set_var("XDG_RUNTIME_DIR", dir.path());
    std::env::set_var("FERROSONIC_TEST_REAP_DAEMON", "1");
    ferrosonic::config::paths::set_config_file(&chosen)?;

    let exe = assert_cmd::cargo::cargo_bin("ferrosonic");
    let pid = i32::try_from(ferrosonic::app::spawn_daemon::spawn_daemon_exe(&exe)?)?;
    let checked = check(dir.path(), &chosen, &other).await;
    unsafe {
        libc::kill(pid, libc::SIGKILL);
        let mut status = 0;
        libc::waitpid(pid, &mut status, 0);
    }
    checked
}

async fn check(dir: &Path, chosen: &Path, other: &Path) -> R {
    let socket = socket_path();
    wait_for_socket(&socket, Duration::from_secs(5)).await?;
    let client = SocketClient::connect(&socket).await?;
    let DaemonResponse::Snapshot(state) = client.request(DaemonRequest::Snapshot).await? else {
        return Err("no snapshot".into());
    };
    assert_eq!(state.config.theme, "Nord");
    assert_eq!(state.config_path, Some(chosen.canonicalize()?));
    client.request(DaemonRequest::SetVolume(41)).await?;
    assert!(std::fs::read_to_string(chosen)?.contains("Volume = 41"));
    assert!(
        !dir.join("config.toml").exists(),
        "the default file is untouched"
    );

    let out = start(dir, &["--config", &other.to_string_lossy()])?;
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        err.contains("already runs with") && err.contains("custom.toml"),
        "{err}"
    );
    Ok(())
}
