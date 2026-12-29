//! `PipeWire` sample rate control

use std::process::{Command, Output};
use std::sync::Arc;

use async_trait::async_trait;
use tokio::process::Command as AsyncCommand;
use tracing::{error, info};

use crate::error::AudioError;

/// Injectable runner for the `pw-metadata` shell-out. Production
/// uses `PwMetadataCommand`; tests use a fake that returns scripted output.
#[async_trait]
pub trait CommandRunner: Send + Sync {
    /// Run `pw-metadata` with `args` asynchronously.
    async fn run(&self, args: &[&str]) -> Result<Output, AudioError>;
    /// Run `pw-metadata` with `args`, blocking the calling thread.
    ///
    /// # Errors
    /// Returns an `AudioError` if the `PipeWire` command fails.
    fn run_blocking(&self, args: &[&str]) -> Result<Output, AudioError>;
}

/// Production [`CommandRunner`] shelling out to `pw-metadata`.
pub struct PwMetadataCommand;

/// The test harness sets `FERROSONIC_NO_PIPEWIRE` (tests/common), so the suite
/// can never change the sample rate of the machine it runs on.
fn check_pipewire_allowed() -> Result<(), AudioError> {
    if std::env::var_os("FERROSONIC_NO_PIPEWIRE").is_some() {
        return Err(AudioError::PipeWire(
            "disabled by FERROSONIC_NO_PIPEWIRE".to_string(),
        ));
    }
    Ok(())
}

#[async_trait]
impl CommandRunner for PwMetadataCommand {
    async fn run(&self, args: &[&str]) -> Result<Output, AudioError> {
        check_pipewire_allowed()?;
        AsyncCommand::new("pw-metadata")
            .args(args)
            .output()
            .await
            .map_err(|e| AudioError::PipeWire(format!("Failed to run pw-metadata: {e}")))
    }

    fn run_blocking(&self, args: &[&str]) -> Result<Output, AudioError> {
        check_pipewire_allowed()?;
        Command::new("pw-metadata")
            .args(args)
            .output()
            .map_err(|e| AudioError::PipeWire(format!("Failed to run pw-metadata: {e}")))
    }
}

/// Manages the `PipeWire` `clock.force-rate` setting via `pw-metadata`.
pub struct PipeWireController {
    current_rate: Option<u32>,
    runner: Arc<dyn CommandRunner>,
}

impl PipeWireController {
    /// Construct with the production `pw-metadata` runner.
    #[must_use]
    pub fn new() -> Self {
        Self::with_runner(Arc::new(PwMetadataCommand))
    }

    /// Construct with an injected runner.
    pub fn with_runner(runner: Arc<dyn CommandRunner>) -> Self {
        Self {
            current_rate: None,
            runner,
        }
    }

    /// Rate this controller last set, if any.
    #[must_use]
    pub const fn get_current_rate(&self) -> Option<u32> {
        self.current_rate
    }

    /// Pin the graph to `rate` Hz via `clock.force-rate`.
    ///
    /// # Errors
    /// Returns an `AudioError` if the `PipeWire` command fails.
    pub async fn set_rate(&mut self, rate: u32) -> Result<(), AudioError> {
        // No cache short-circuit: external pw-metadata changes would
        // make the cache stale and bit-perfect would silently break.
        info!("Setting PipeWire sample rate to {} Hz", rate);
        let rate_str = rate.to_string();
        let output = self
            .runner
            .run(&["-n", "settings", "0", "clock.force-rate", &rate_str])
            .await?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(AudioError::PipeWire(format!(
                "pw-metadata failed: {stderr}"
            )));
        }
        self.current_rate = Some(rate);
        Ok(())
    }

    /// Release the rate pin so the graph follows streams again. Does nothing
    /// without a pin of our own: another program may hold one.
    ///
    /// # Errors
    /// Returns an `AudioError` if the `PipeWire` command fails.
    pub async fn clear_forced_rate(&mut self) -> Result<(), AudioError> {
        if self.current_rate.is_none() {
            return Ok(());
        }
        info!("Clearing PipeWire forced sample rate");
        let output = self
            .runner
            .run(&["-n", "settings", "0", "clock.force-rate", "0"])
            .await?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(AudioError::PipeWire(format!(
                "pw-metadata failed: {stderr}"
            )));
        }
        self.current_rate = None;
        Ok(())
    }
}

impl Default for PipeWireController {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for PipeWireController {
    fn drop(&mut self) {
        if self.current_rate.is_none() {
            return;
        }
        // Released, never put back to a rate read at start: that rate can be a
        // stale pin of another ferrosonic. A worker thread with a 3s join
        // timeout keeps a hung pw-metadata from blocking process exit.
        let runner = self.runner.clone();
        let handle = std::thread::spawn(move || {
            if let Err(e) = runner.run_blocking(&["-n", "settings", "0", "clock.force-rate", "0"]) {
                error!("Could not release the PipeWire sample rate: {e}");
            }
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !handle.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !handle.is_finished() {
            error!("PipeWire release-on-drop timed out; abandoning worker thread");
        }
    }
}
