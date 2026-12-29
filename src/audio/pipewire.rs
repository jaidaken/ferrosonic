//! `PipeWire` sample rate control

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use async_trait::async_trait;
use tokio::process::Command as AsyncCommand;
use tracing::{error, info, warn};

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

const RATE_KEY: &str = "clock.force-rate";
/// A pin note is `<prefix><pid>` and holds the pinned rate.
const PIN_NOTE_PREFIX: &str = "pipewire-pin.";

fn check_status(output: &Output) -> Result<(), AudioError> {
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(AudioError::PipeWire(format!(
        "pw-metadata failed: {stderr}"
    )))
}

/// The rate in a `pw-metadata` listing: `... key:'clock.force-rate' value:'44100' ...`.
fn listed_rate(listing: &str) -> Option<u32> {
    let line = listing.lines().find(|l| l.contains(RATE_KEY))?;
    let value = line.split_once("value:'")?.1;
    value.split_once('\'')?.0.parse().ok()
}

fn process_is_alive(pid: libc::pid_t) -> bool {
    // Signal 0 only checks that the process exists; EPERM means it does.
    let sent = unsafe { libc::kill(pid, 0) };
    sent == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Manages the `PipeWire` `clock.force-rate` setting via `pw-metadata`.
pub struct PipeWireController {
    current_rate: Option<u32>,
    runner: Arc<dyn CommandRunner>,
    /// Directory of the pin notes: a killed player leaves its note behind, and
    /// the next start then knows which pin to release.
    note_dir: Option<PathBuf>,
}

impl PipeWireController {
    /// Construct with the production `pw-metadata` runner.
    #[must_use]
    pub fn new() -> Self {
        let note_dir = crate::ipc::path::socket_path()
            .parent()
            .map(Path::to_path_buf);
        Self {
            current_rate: None,
            runner: Arc::new(PwMetadataCommand),
            note_dir,
        }
    }

    /// Construct with an injected runner.
    pub fn with_runner(runner: Arc<dyn CommandRunner>) -> Self {
        Self {
            current_rate: None,
            runner,
            note_dir: None,
        }
    }

    /// Keep the pin notes in `dir`.
    #[must_use]
    pub fn with_note_dir(mut self, dir: PathBuf) -> Self {
        self.note_dir = Some(dir);
        self
    }

    fn own_note(&self) -> Option<PathBuf> {
        let name = format!("{PIN_NOTE_PREFIX}{}", std::process::id());
        self.note_dir.as_ref().map(|dir| dir.join(name))
    }

    /// Record `rate` as the pin this process holds; `None` removes the record.
    fn note_pin(&self, rate: Option<u32>) {
        let Some(path) = self.own_note() else { return };
        let noted = rate.map_or_else(
            || remove_note(&path),
            |rate| {
                crate::ipc::path::ensure_parent_dir(&path)?;
                crate::io_util::atomic_write_bytes(&path, rate.to_string().as_bytes())
            },
        );
        if let Err(e) = noted {
            warn!("Could not update the PipeWire pin note: {e}");
        }
    }

    /// Release a pin that a killed player left behind. A pin with another rate
    /// than the player noted belongs to another program and stays.
    pub async fn release_orphaned_pins(&self) {
        let Some(dir) = &self.note_dir else { return };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let pid = name
                .to_str()
                .and_then(|n| n.strip_prefix(PIN_NOTE_PREFIX))
                .and_then(|n| n.parse().ok());
            if pid.is_none_or(process_is_alive) {
                continue;
            }
            let path = entry.path();
            let noted = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| text.trim().parse().ok());
            let released = match noted {
                Some(rate) => self.release_if_pinned_to(rate).await,
                None => Ok(()),
            };
            // A note that could not be used stays for the next start.
            match released.map(|()| remove_note(&path)) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => warn!("Could not remove {}: {e}", path.display()),
                Err(e) => warn!("Could not release a killed player's sample rate: {e}"),
            }
        }
    }

    async fn release_if_pinned_to(&self, rate: u32) -> Result<(), AudioError> {
        let listing = self.runner.run(&["-n", "settings", "0", RATE_KEY]).await?;
        check_status(&listing)?;
        if listed_rate(&String::from_utf8_lossy(&listing.stdout)) != Some(rate) {
            return Ok(());
        }
        info!("Releasing the {rate} Hz pin of a killed player");
        self.write_rate(0).await
    }

    async fn write_rate(&self, rate: u32) -> Result<(), AudioError> {
        let rate = rate.to_string();
        let output = self
            .runner
            .run(&["-n", "settings", "0", RATE_KEY, &rate])
            .await?;
        check_status(&output)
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
        // Noted first: a kill right after the pin must not leave it unrecorded.
        self.note_pin(Some(rate));
        if let Err(e) = self.write_rate(rate).await {
            self.note_pin(self.current_rate);
            return Err(e);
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
        self.write_rate(0).await?;
        self.current_rate = None;
        self.note_pin(None);
        Ok(())
    }
}

/// Remove a pin note; a note that is not there is fine.
fn remove_note(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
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
        let note = self.own_note();
        let handle = std::thread::spawn(move || {
            let released = runner
                .run_blocking(&["-n", "settings", "0", RATE_KEY, "0"])
                .and_then(|output| check_status(&output));
            match (released, note) {
                (Ok(()), Some(note)) => {
                    if let Err(e) = remove_note(&note) {
                        warn!("Could not remove {}: {e}", note.display());
                    }
                }
                (Ok(()), None) => {}
                (Err(e), _) => error!("Could not release the PipeWire sample rate: {e}"),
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
