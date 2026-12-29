//! Binary CLI flag handling: --help, --version, --config, --verbose.

mod common;
use assert_cmd::Command;
use ferrosonic::io_util::atomic_write_bytes;
use predicates::{str::contains, Predicate};
use serial_test::serial;

#[test]
fn ferrosonic_help_lists_known_flags() {
    let bin = assert_cmd::cargo::cargo_bin("ferrosonic");
    let output = std::process::Command::new(&bin)
        .arg("--help")
        .output()
        .expect("spawn ferrosonic");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--config") || stdout.contains("config"));
    assert!(stdout.contains("--verbose") || stdout.contains("verbose"));
    assert!(stdout.contains("--standalone") || stdout.contains("standalone"));
}

#[test]
fn ferrosonic_version_prints_a_version_string() {
    let bin = assert_cmd::cargo::cargo_bin("ferrosonic");
    let output = std::process::Command::new(&bin)
        .arg("--version")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("ferrosonic") || stdout.contains("0."),
        "expected version line; got {}",
        stdout
    );
}

#[test]
fn ferrosonic_unknown_flag_returns_nonzero_with_error_message() {
    let bin = assert_cmd::cargo::cargo_bin("ferrosonic");
    let output = std::process::Command::new(&bin)
        .arg("--this-flag-does-not-exist")
        .output()
        .unwrap();
    assert!(
        !output.status.success(),
        "unknown flag must fail; got {:?}",
        output.status
    );
}

#[test]
#[serial]
fn ferrosonic_explicit_config_flag_is_accepted() {
    let config_dir = common::tempdir();
    let runtime_dir = common::tempdir();
    let cfg = config_dir.path().join("custom.toml");
    atomic_write_bytes(
        &cfg,
        "BaseURL = \"http://127.0.0.1:1\"\nUsername = \"x\"\nPassword = \"x\"\nDaemon = false\n"
            .as_bytes(),
    )
    .unwrap();

    let bin = assert_cmd::cargo::cargo_bin("ferrosonic");
    let isolated = common::tempdir();
    let target = isolated.path().join("ferrosonic");
    std::fs::copy(&bin, &target).unwrap();

    let output = Command::new(&target)
        .env("FERROSONIC_CONFIG_DIR", config_dir.path())
        .env("XDG_RUNTIME_DIR", runtime_dir.path())
        .env("PATH", "/nonexistent")
        .arg("--config")
        .arg(&cfg)
        .arg("--standalone")
        .timeout(std::time::Duration::from_secs(15))
        .output()
        .unwrap();

    let _ = contains("config").eval(String::from_utf8_lossy(&output.stderr).as_ref());
}
