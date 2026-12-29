//! pipewire CommandRunner injection: set_rate / clear_forced_rate /
//! Drop release exercised against a fake pw-metadata.

mod common;

use std::os::unix::process::ExitStatusExt;
use std::process::Output;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use ferrosonic::audio::pipewire::{CommandRunner, PipeWireController};
use ferrosonic::error::AudioError;

#[derive(Default)]
struct FakeRunnerState {
    calls: Vec<Vec<String>>,
    fail_next: Option<String>,
    fail_status: bool,
}

#[derive(Clone)]
struct FakeRunner {
    inner: Arc<Mutex<FakeRunnerState>>,
}

impl FakeRunner {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(FakeRunnerState::default())),
        }
    }

    fn fail_next_with(&self, msg: &str) {
        self.inner.lock().unwrap().fail_next = Some(msg.to_string());
    }

    fn fail_with_nonzero_status(&self) {
        self.inner.lock().unwrap().fail_status = true;
    }

    fn calls(&self) -> Vec<Vec<String>> {
        self.inner.lock().unwrap().calls.clone()
    }
}

fn capture(state: &mut FakeRunnerState, args: &[&str]) -> Result<Output, AudioError> {
    state
        .calls
        .push(args.iter().map(|s| s.to_string()).collect());
    if let Some(msg) = state.fail_next.take() {
        return Err(AudioError::PipeWire(msg));
    }
    let (code, stderr) = if state.fail_status {
        (1, b"bad".to_vec())
    } else {
        (0, Vec::new())
    };
    Ok(Output {
        status: std::process::ExitStatus::from_raw(code << 8),
        stdout: Vec::new(),
        stderr,
    })
}

#[async_trait]
impl CommandRunner for FakeRunner {
    async fn run(&self, args: &[&str]) -> Result<Output, AudioError> {
        capture(&mut self.inner.lock().unwrap(), args)
    }

    fn run_blocking(&self, args: &[&str]) -> Result<Output, AudioError> {
        capture(&mut self.inner.lock().unwrap(), args)
    }
}

#[tokio::test]
async fn set_rate_invokes_runner_with_expected_args() {
    let runner = FakeRunner::new();
    let mut ctrl = PipeWireController::with_runner(Arc::new(runner.clone()));
    ctrl.set_rate(96000).await.expect("set_rate ok");
    assert_eq!(ctrl.get_current_rate(), Some(96000));
    let calls = runner.calls();
    assert!(calls
        .iter()
        .any(|c| c.contains(&"96000".to_string()) && c.contains(&"clock.force-rate".to_string())));
}

#[tokio::test]
async fn set_rate_with_same_value_still_issues_pw_metadata() {
    // External pw-metadata changes would make a cache short-circuit
    // silently break bit-perfect, so set_rate always issues.
    let runner = FakeRunner::new();
    let mut ctrl = PipeWireController::with_runner(Arc::new(runner.clone()));
    ctrl.set_rate(44100).await.unwrap();
    let calls_before = runner.calls().len();
    ctrl.set_rate(44100).await.unwrap();
    let calls_after = runner.calls().len();
    assert!(
        calls_after > calls_before,
        "second set_rate must still run pw-metadata"
    );
}

#[tokio::test]
async fn set_rate_propagates_runner_error() {
    let runner = FakeRunner::new();
    let mut ctrl = PipeWireController::with_runner(Arc::new(runner.clone()));
    runner.fail_next_with("boom");
    let r = ctrl.set_rate(48000).await;
    assert!(r.is_err());
    assert_eq!(ctrl.get_current_rate(), None);
}

#[tokio::test]
async fn set_rate_propagates_nonzero_exit_as_error() {
    let runner = FakeRunner::new();
    let mut ctrl = PipeWireController::with_runner(Arc::new(runner.clone()));
    runner.fail_with_nonzero_status();
    let r = ctrl.set_rate(48000).await;
    assert!(r.is_err(), "nonzero exit must map to AudioError");
}

#[tokio::test]
async fn clear_forced_rate_invokes_runner_with_zero() {
    let runner = FakeRunner::new();
    let mut ctrl = PipeWireController::with_runner(Arc::new(runner.clone()));
    ctrl.set_rate(48000).await.unwrap();
    ctrl.clear_forced_rate().await.expect("clear ok");
    assert_eq!(ctrl.get_current_rate(), None);
    let calls = runner.calls();
    assert!(
        calls.iter().any(|c| c.contains(&"0".to_string())),
        "must call with value 0; got {:?}",
        calls
    );
}

#[tokio::test]
async fn clear_forced_rate_propagates_runner_error() {
    let runner = FakeRunner::new();
    let mut ctrl = PipeWireController::with_runner(Arc::new(runner.clone()));
    ctrl.set_rate(48000).await.unwrap();
    runner.fail_next_with("dead");
    let r = ctrl.clear_forced_rate().await;
    assert!(r.is_err());
}

#[tokio::test]
async fn drop_releases_the_pin() {
    let runner = FakeRunner::new();
    {
        let mut ctrl = PipeWireController::with_runner(Arc::new(runner.clone()));
        ctrl.set_rate(44100).await.unwrap();
    }
    let values: Vec<String> = runner.calls().iter().map(|c| c[4].clone()).collect();
    assert_eq!(values, ["44100", "0"]);
}

#[tokio::test]
async fn without_a_pin_nothing_touches_pipewire() {
    let runner = FakeRunner::new();
    {
        let mut ctrl = PipeWireController::with_runner(Arc::new(runner.clone()));
        ctrl.clear_forced_rate().await.unwrap();
    }
    assert!(runner.calls().is_empty(), "got {:?}", runner.calls());
}

#[tokio::test]
#[serial_test::serial]
async fn the_test_guard_blocks_the_real_pw_metadata() {
    let _dir = common::tempdir();
    let mut ctrl = PipeWireController::new();
    assert!(ctrl.set_rate(48000).await.is_err());
    assert_eq!(ctrl.get_current_rate(), None);
}
