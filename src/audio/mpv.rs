//! mpv process ownership and JSON IPC control.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::UnixStream;
use tokio::sync::{oneshot, Mutex as TokioMutex};
use tokio::time::{sleep, timeout};
use tracing::{debug, info, trace, warn};

use crate::config::paths::mpv_socket_path;
use crate::config::{clamp_replay_gain_preamp, ReplayGainMode};
use crate::error::AudioError;
use crate::proc_util::set_die_with_parent;

/// Overall deadline for a single `send_command`. Without this, a hung
/// mpv would freeze every audio operation since the controller mutex
/// serialises all IPC.
const COMMAND_DEADLINE: Duration = Duration::from_secs(5);

type PendingMap = Arc<TokioMutex<HashMap<u64, oneshot::Sender<Result<Option<Value>, AudioError>>>>>;
const EVENT_CHANNEL_CAP: usize = 64;

#[derive(Debug, Serialize)]
struct MpvCommand {
    command: Vec<Value>,
    request_id: u64,
}

#[derive(Debug, Deserialize)]
struct MpvResponse {
    #[serde(default)]
    request_id: Option<u64>,
    #[serde(default)]
    data: Option<Value>,
    #[serde(default)]
    error: String,
}

#[derive(Debug, Deserialize)]
struct MpvEvent {
    event: String,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    file_error: Option<String>,
}

/// Typed mpv event surface for daemon consumers; raw event fields stay private.
#[derive(Debug, Clone)]
pub enum MpvEventKind {
    /// Playback of the current file ended.
    EndFile {
        /// mpv's end reason, e.g. `"eof"`, `"stop"` or `"error"`.
        reason: String,
        /// mpv's error text when `reason` is `"error"`, e.g. `"loading failed"`.
        file_error: Option<String>,
    },
    /// mpv started loading a new file.
    StartFile,
    /// The new file finished loading and playback begins.
    FileLoaded,
    /// Any other mpv event, carrying its raw name.
    Other(String),
}

/// Owner of the mpv child process and its JSON IPC socket.
pub struct MpvController {
    socket_path: PathBuf,
    process: Option<Child>,
    request_id: AtomicU64,
    writer: Option<OwnedWriteHalf>,
    /// Outstanding requests keyed by `request_id`; reader task resolves.
    pending: PendingMap,
    /// Background reader task; aborted on disconnect/shutdown.
    reader_handle: Option<tokio::task::JoinHandle<()>>,
    /// Broadcast of typed mpv events to daemon consumers.
    event_tx: tokio::sync::broadcast::Sender<MpvEventKind>,
    /// `(major, minor)` from `mpv-version`, probed on connect. `None` until
    /// probed or if the probe fails; gates the 0.38+ 5-arg loadfile form.
    mpv_version: Option<(u16, u16)>,
    /// Replay gain mode and preamp (dB) given to mpv at launch and on change.
    replay_gain: (ReplayGainMode, i8),
}

/// Parse `(major, minor)` from an mpv version string such as `mpv 0.41.0`.
fn parse_mpv_version(raw: &str) -> Option<(u16, u16)> {
    let start = raw.find(|c: char| c.is_ascii_digit())?;
    let digits: String = raw[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let mut parts = digits.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

impl MpvController {
    /// Construct against the default runtime-dir socket path.
    #[must_use]
    pub fn new() -> Self {
        Self::with_socket_path(mpv_socket_path())
    }

    /// Test seam: point the controller at a specific socket path. Does not spawn mpv or connect; call [`start`](Self::start) or [`connect_to_existing`](Self::connect_to_existing) to begin IPC.
    ///
    /// ```
    /// use std::path::PathBuf;
    /// use ferrosonic::audio::mpv::MpvController;
    /// let mut ctrl = MpvController::with_socket_path(PathBuf::from("/tmp/ferrosonic-doctest.sock"));
    /// assert!(!ctrl.is_running(), "fresh controller has no IPC yet");
    /// ```
    #[must_use]
    pub fn with_socket_path(socket_path: PathBuf) -> Self {
        let (event_tx, _) = tokio::sync::broadcast::channel(EVENT_CHANNEL_CAP);
        Self {
            socket_path,
            process: None,
            request_id: AtomicU64::new(1),
            writer: None,
            pending: Arc::new(TokioMutex::new(HashMap::new())),
            reader_handle: None,
            event_tx,
            mpv_version: None,
            replay_gain: (ReplayGainMode::Off, 0),
        }
    }

    /// `(major, minor)` of the connected mpv, or `None` if not yet probed.
    #[must_use]
    pub const fn mpv_version(&self) -> Option<(u16, u16)> {
        self.mpv_version
    }

    /// Whether the connected mpv supports the 0.38+ 5-arg `loadfile` insertion
    /// index (and thus the `start=` decode-from-offset form). Unknown version
    /// is treated as capable, since modern mpv is the common case.
    #[must_use]
    pub fn supports_loadfile_index(&self) -> bool {
        self.mpv_version.is_none_or(|v| v >= (0, 38))
    }

    /// Subscribe to the typed event stream. Multiple subscribers are supported; each gets every event from subscription onwards. Channel capacity is fixed at [`EVENT_CHANNEL_CAP`]; slow consumers see `RecvError::Lagged`.
    ///
    /// ```
    /// use std::path::PathBuf;
    /// use ferrosonic::audio::mpv::MpvController;
    /// let ctrl = MpvController::with_socket_path(PathBuf::from("/tmp/ferrosonic-doctest-sub.sock"));
    /// let rx = ctrl.subscribe_events();
    /// assert_eq!(rx.len(), 0, "no events have been emitted yet");
    /// ```
    pub fn subscribe_events(&self) -> tokio::sync::broadcast::Receiver<MpvEventKind> {
        self.event_tx.subscribe()
    }

    /// Test seam: connect to an mpv socket that's already listening.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn connect_to_existing(&mut self) -> Result<(), AudioError> {
        if !self.socket_path.exists() {
            return Err(AudioError::MpvIpc(format!(
                "Socket {} does not exist",
                self.socket_path.display()
            )));
        }
        self.connect().await
    }

    /// Spawn mpv (if not already alive) and connect to its IPC socket.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn start(&mut self) -> Result<(), AudioError> {
        // Reap an exited child so a fresh mpv can be spawned. Without
        // this, an mpv crash leaves self.process = Some(<exited Child>)
        // and start_mpv() silently no-ops on every subsequent call.
        if let Some(child) = self.process.as_mut() {
            match child.try_wait() {
                Ok(None) => return Ok(()),
                Ok(Some(status)) => {
                    warn!("mpv exited ({:?}), respawning", status);
                    self.tear_down_connection().await;
                }
                Err(e) => {
                    // try_wait Err means the process state is unknown;
                    // treat as dead and respawn rather than silently
                    // returning Ok and leaving the daemon half-broken.
                    warn!("mpv try_wait failed ({}), forcing respawn", e);
                    self.tear_down_connection().await;
                }
            }
        }
        let _ = std::fs::remove_file(&self.socket_path);
        info!("Starting MPV with socket: {}", self.socket_path.display());

        let mut cmd = Command::new("mpv");
        cmd.arg("--idle")
            .arg("--no-video")
            .arg("--no-terminal")
            // Name the PipeWire stream so mixers don't match a foreign mpv .desktop entry.
            .arg("--audio-client-name=ferrosonic")
            .arg("--gapless-audio=yes")
            .arg("--prefetch-playlist=yes")
            .arg("--cache=yes")
            .arg("--cache-secs=120")
            .arg("--demuxer-max-bytes=100MiB")
            // No --audio-stream-silence: let PipeWire suspend the device
            // when paused/idle so the system sample rate can change.
            // Don't pause while waiting for the initial cache to fill —
            // start playback as soon as the decoder has bytes, which is
            // what we want for a music TUI.
            .arg("--cache-pause-initial=no")
            // And don't pause on cache underrun later either.
            .arg("--cache-pause=no")
            .args(self.replay_gain_args())
            .arg(format!("--input-ipc-server={}", self.socket_path.display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        set_die_with_parent(&mut cmd);
        let child = cmd.spawn().map_err(AudioError::MpvSpawn)?;
        self.process = Some(child);

        for _ in 0..50 {
            if self.socket_path.exists() {
                sleep(Duration::from_millis(50)).await;
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }

        if !self.socket_path.exists() {
            return Err(AudioError::MpvIpc("Socket not created".to_string()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(&self.socket_path, std::fs::Permissions::from_mode(0o600));
        }

        self.connect().await?;
        info!("MPV started successfully");
        Ok(())
    }

    /// mpv launch flags for the stored replay gain setting. Clipping stays
    /// prevented (`replaygain-clip=no`): mpv lowers the gain so the tagged
    /// peak stays at or below full scale.
    fn replay_gain_args(&self) -> [String; 3] {
        let (mode, preamp) = self.replay_gain;
        [
            format!("--replaygain={}", mode.mpv_value()),
            format!("--replaygain-preamp={}", clamp_replay_gain_preamp(preamp)),
            "--replaygain-clip=no".to_string(),
        ]
    }

    /// Store the replay gain setting for the next mpv launch and, when mpv is
    /// connected, apply it to the running process at once. mpv re-reads the
    /// options for the playing track, so no restart or reload is needed.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn set_replay_gain(
        &mut self,
        mode: ReplayGainMode,
        preamp_db: i8,
    ) -> Result<(), AudioError> {
        let preamp = clamp_replay_gain_preamp(preamp_db);
        self.replay_gain = (mode, preamp);
        if self.writer.is_none() {
            return Ok(());
        }
        debug!("Setting ReplayGain to {} {} dB", mode.label(), preamp);
        self.send_command(vec![
            json!("set_property"),
            json!("replaygain"),
            json!(mode.mpv_value()),
        ])
        .await?;
        self.send_command(vec![
            json!("set_property"),
            json!("replaygain-preamp"),
            json!(f64::from(preamp)),
        ])
        .await?;
        self.send_command(vec![
            json!("set_property"),
            json!("replaygain-clip"),
            json!(false),
        ])
        .await?;
        Ok(())
    }

    async fn connect(&mut self) -> Result<(), AudioError> {
        let stream = UnixStream::connect(&self.socket_path)
            .await
            .map_err(AudioError::MpvSocket)?;
        let (read_half, write_half) = stream.into_split();
        self.writer = Some(write_half);

        let pending = self.pending.clone();
        let events = self.event_tx.clone();
        let handle = tokio::spawn(reader_loop(BufReader::new(read_half), pending, events));
        self.reader_handle = Some(handle);

        self.mpv_version = self.probe_mpv_version().await;
        debug!("Connected to MPV socket (version {:?})", self.mpv_version);
        Ok(())
    }

    /// Read and parse `mpv-version`; `None` if the property is missing or
    /// unparseable. A transport failure is logged (not silently dropped) and
    /// also yields `None`, which `supports_loadfile_index` treats as capable.
    async fn probe_mpv_version(&mut self) -> Option<(u16, u16)> {
        let data = match self
            .send_command(vec![json!("get_property"), json!("mpv-version")])
            .await
        {
            Ok(data) => data?,
            Err(e) => {
                warn!("Could not probe mpv version ({e}); assuming a modern loadfile contract");
                return None;
            }
        };
        parse_mpv_version(data.as_str()?)
    }

    async fn tear_down_connection(&mut self) {
        if let Some(h) = self.reader_handle.take() {
            h.abort();
        }
        self.writer = None;
        self.process = None;
        // Fail any in-flight requests so callers don't hang.
        let mut p = self.pending.lock().await;
        for (_, tx) in p.drain() {
            let _ = tx.send(Err(AudioError::MpvIpc("connection torn down".to_string())));
        }
    }

    /// Whether the IPC connection and mpv process are both alive; clears dead state as a side effect.
    pub fn is_running(&mut self) -> bool {
        if self.writer.is_none() {
            return false;
        }
        // Reader task may have ended after a socket close; if so, drop
        // the writer too so callers see a consistent dead state.
        if let Some(h) = self.reader_handle.as_ref() {
            if h.is_finished() {
                self.reader_handle = None;
                self.writer = None;
                self.process = None;
                return false;
            }
        }
        match self.process.as_mut() {
            None => self.writer.is_some(),
            Some(child) => {
                if matches!(child.try_wait(), Ok(None)) {
                    true
                } else {
                    self.writer = None;
                    self.process = None;
                    if let Some(h) = self.reader_handle.take() {
                        h.abort();
                    }
                    false
                }
            }
        }
    }

    async fn send_command(&mut self, args: Vec<Value>) -> Result<Option<Value>, AudioError> {
        let request_id = self.request_id.fetch_add(1, Ordering::SeqCst);
        let cmd = MpvCommand {
            command: args,
            request_id,
        };
        let mut json = serde_json::to_vec(&cmd)?;
        json.push(b'\n');
        debug!("Sending MPV command (req {})", request_id);

        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(request_id, tx);

        {
            let Some(writer) = self.writer.as_mut() else {
                self.pending.lock().await.remove(&request_id);
                return Err(AudioError::MpvNotRunning);
            };
            if let Err(e) = writer.write_all(&json).await {
                self.pending.lock().await.remove(&request_id);
                return Err(AudioError::MpvIpc(e.to_string()));
            }
            if let Err(e) = writer.flush().await {
                self.pending.lock().await.remove(&request_id);
                return Err(AudioError::MpvIpc(e.to_string()));
            }
        }

        match timeout(COMMAND_DEADLINE, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => {
                // Sender dropped without sending: reader task exited.
                Err(AudioError::MpvIpc("reader task ended".to_string()))
            }
            Err(_) => {
                self.pending.lock().await.remove(&request_id);
                Err(AudioError::MpvIpc(format!(
                    "mpv command timeout after {COMMAND_DEADLINE:?} (req {request_id})"
                )))
            }
        }
    }

    /// Replace the playlist with `path` and start playing it.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn loadfile(&mut self, path: &str) -> Result<(), AudioError> {
        info!("Loading: {}", path.split('?').next().unwrap_or(path));
        // mpv keeps `pause` across loadfile; clear it so this is the
        // unambiguous play-now primitive (paused load = loadfile_paused).
        self.send_command(vec![json!("set_property"), json!("pause"), json!(false)])
            .await?;
        self.send_command(vec![json!("loadfile"), json!(path), json!("replace")])
            .await?;
        Ok(())
    }

    /// Replace the playlist with `path` and begin playback at `start_secs`.
    /// mpv decodes from the offset directly, so there is no post-load seek to
    /// race the async network load (mpv 0.38+ 5-arg loadfile).
    ///
    /// # Errors
    ///
    /// Returns an error if the mpv IPC `loadfile` command fails.
    pub async fn loadfile_at(&mut self, path: &str, start_secs: f64) -> Result<(), AudioError> {
        info!(
            "Loading at {}s: {}",
            start_secs,
            path.split('?').next().unwrap_or(path)
        );
        self.send_command(vec![
            json!("loadfile"),
            json!(path),
            json!("replace"),
            json!(-1),
            json!(format!("start={}", start_secs)),
        ])
        .await?;
        Ok(())
    }

    /// Replace the playlist with `path` and load it paused, so the caller
    /// can probe the decoded rate and re-clock the device in silence before
    /// unpausing. mpv's `pause` property persists across `loadfile`, so
    /// setting it first leaves the new track paused.
    ///
    /// # Errors
    ///
    /// Returns an error if either mpv IPC command fails.
    pub async fn loadfile_paused(&mut self, path: &str) -> Result<(), AudioError> {
        self.send_command(vec![json!("set_property"), json!("pause"), json!(true)])
            .await?;
        info!("Loading paused: {}", path.split('?').next().unwrap_or(path));
        self.send_command(vec![json!("loadfile"), json!(path), json!("replace")])
            .await?;
        Ok(())
    }

    /// Like [`loadfile_paused`](Self::loadfile_paused) but decoding begins at
    /// `start_secs` (mpv 0.38+ 5-arg loadfile), for resume-from-position.
    ///
    /// # Errors
    ///
    /// Returns an error if either mpv IPC command fails.
    pub async fn loadfile_at_paused(
        &mut self,
        path: &str,
        start_secs: f64,
    ) -> Result<(), AudioError> {
        self.send_command(vec![json!("set_property"), json!("pause"), json!(true)])
            .await?;
        info!(
            "Loading paused at {}s: {}",
            start_secs,
            path.split('?').next().unwrap_or(path)
        );
        self.send_command(vec![
            json!("loadfile"),
            json!(path),
            json!("replace"),
            json!(-1),
            json!(format!("start={}", start_secs)),
        ])
        .await?;
        Ok(())
    }

    /// Append `path` to the playlist without interrupting playback.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn loadfile_append(&mut self, path: &str) -> Result<(), AudioError> {
        debug!(
            "Appending to playlist: {}",
            path.split('?').next().unwrap_or(path)
        );
        self.send_command(vec![json!("loadfile"), json!(path), json!("append")])
            .await?;
        Ok(())
    }

    /// Remove the playlist entry at `index`.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn playlist_remove(&mut self, index: usize) -> Result<(), AudioError> {
        debug!("Removing playlist entry {}", index);
        self.send_command(vec![json!("playlist-remove"), json!(index)])
            .await?;
        Ok(())
    }

    /// Advance to the next playlist entry, forcing past the last one.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn playlist_next(&mut self) -> Result<(), AudioError> {
        debug!("Advancing to next playlist entry");
        // `force` advances even at the last entry; we always control
        // the playlist so this is safe.
        self.send_command(vec![json!("playlist-next"), json!("force")])
            .await?;
        Ok(())
    }

    /// Current playlist position, or `None` when nothing is loaded.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_playlist_pos(&mut self) -> Result<Option<i64>, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("playlist-pos")])
            .await?;
        Ok(data.and_then(|v| v.as_i64()))
    }

    /// Number of playlist entries; 0 when unavailable.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_playlist_count(&mut self) -> Result<usize, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("playlist-count")])
            .await?;
        Ok(crate::num::usize_sat(
            data.and_then(|v| v.as_u64()).unwrap_or(0),
        ))
    }

    /// Pause playback. Idempotent if already paused.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn pause(&mut self) -> Result<(), AudioError> {
        debug!("Pausing playback");
        self.send_command(vec![json!("set_property"), json!("pause"), json!(true)])
            .await?;
        Ok(())
    }

    /// Resume playback. Idempotent if already playing.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn resume(&mut self) -> Result<(), AudioError> {
        debug!("Resuming playback");
        self.send_command(vec![json!("set_property"), json!("pause"), json!(false)])
            .await?;
        Ok(())
    }

    /// Flip the pause state; returns `true` when playback is now paused.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn toggle_pause(&mut self) -> Result<bool, AudioError> {
        let paused = self.is_paused().await?;
        if paused {
            self.resume().await?;
        } else {
            self.pause().await?;
        }
        Ok(!paused)
    }

    /// Whether playback is currently paused; `false` when unknown.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn is_paused(&mut self) -> Result<bool, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("pause")])
            .await?;
        Ok(data.and_then(|v| v.as_bool()).unwrap_or(false))
    }

    /// Stop playback and unload the current file.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn stop(&mut self) -> Result<(), AudioError> {
        debug!("Stopping playback");
        self.send_command(vec![json!("stop")]).await?;
        Ok(())
    }

    /// Seek to an absolute position in seconds.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn seek(&mut self, position: f64) -> Result<(), AudioError> {
        debug!("Seeking to {:.1}s", position);
        self.send_command(vec![json!("seek"), json!(position), json!("absolute")])
            .await?;
        Ok(())
    }

    /// Seek by a signed offset in seconds from the current position.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn seek_relative(&mut self, offset: f64) -> Result<(), AudioError> {
        debug!("Seeking {:+.1}s", offset);
        self.send_command(vec![json!("seek"), json!(offset), json!("relative")])
            .await?;
        Ok(())
    }

    /// Playback position in seconds; 0.0 when unknown.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_time_pos(&mut self) -> Result<f64, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("time-pos")])
            .await?;
        Ok(data.and_then(|v| v.as_f64()).unwrap_or(0.0))
    }

    /// Track duration in seconds; 0.0 when unknown.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_duration(&mut self) -> Result<f64, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("duration")])
            .await?;
        Ok(data.and_then(|v| v.as_f64()).unwrap_or(0.0))
    }

    /// Set playback volume, clamped to 0-100.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn set_volume(&mut self, volume: i32) -> Result<(), AudioError> {
        debug!("Setting volume to {}", volume);
        self.send_command(vec![
            json!("set_property"),
            json!("volume"),
            json!(volume.clamp(0, 100)),
        ])
        .await?;
        Ok(())
    }

    /// What mpv decodes now: sample rate, then the details. A value it does not know is `None`.
    pub(crate) async fn audio_params(
        &mut self,
    ) -> (Option<u32>, crate::daemon::state::AudioDetails) {
        let rate = self.get_sample_rate().await.ok().flatten();
        let depth = self.get_bit_depth().await.ok().flatten();
        let format = self.get_audio_format().await.ok().flatten();
        let channels = self.get_channels().await.ok().flatten();
        (rate, (depth, format, channels))
    }

    /// Decoded sample rate in Hz of the playing track.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_sample_rate(&mut self) -> Result<Option<u32>, AudioError> {
        let data = self
            .send_command(vec![
                json!("get_property"),
                json!("audio-params/samplerate"),
            ])
            .await?;
        Ok(data.and_then(|v| v.as_u64()).map(crate::num::u32_sat))
    }

    /// Bit depth inferred from mpv's audio format string.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_bit_depth(&mut self) -> Result<Option<u32>, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("audio-params/format")])
            .await?;
        let format = data.and_then(|v| v.as_str().map(String::from));
        Ok(format.and_then(|f| {
            if f.contains("32") || f.contains("float") {
                Some(32)
            } else if f.contains("24") {
                Some(24)
            } else if f.contains("16") {
                Some(16)
            } else if f.contains('8') {
                Some(8)
            } else {
                None
            }
        }))
    }

    /// Raw mpv audio format string, e.g. `"s32"` or `"floatp"`.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_audio_format(&mut self) -> Result<Option<String>, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("audio-params/format")])
            .await?;
        Ok(data.and_then(|v| v.as_str().map(String::from)))
    }

    /// Codec name of the current audio track (`audio-codec-name`), e.g.
    /// `"flac"`, `"mp3"`; `None` before the track is probed.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_audio_codec_name(&mut self) -> Result<Option<String>, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("audio-codec-name")])
            .await?;
        Ok(data
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.is_empty()))
    }

    /// Demuxer-reported audio bitrate in bits per second (`audio-bitrate`);
    /// `None` when mpv has no estimate yet.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_audio_bitrate(&mut self) -> Result<Option<u64>, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("audio-bitrate")])
            .await?;
        Ok(data
            .and_then(|v| v.as_f64())
            .filter(|b| *b > 0.0)
            .map(crate::num::whole))
    }

    /// Current network read speed into the demuxer cache in bytes per second
    /// (`cache-speed`); `None` when mpv is not reading from a stream.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_cache_speed(&mut self) -> Result<Option<u64>, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("cache-speed")])
            .await?;
        Ok(data
            .and_then(|v| v.as_f64())
            .filter(|b| *b >= 0.0)
            .map(crate::num::whole))
    }

    /// Channel layout label, e.g. `"Stereo"` or `"5ch"`.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn get_channels(&mut self) -> Result<Option<String>, AudioError> {
        let data = self
            .send_command(vec![
                json!("get_property"),
                json!("audio-params/channel-count"),
            ])
            .await?;
        let count = data.and_then(|v| v.as_u64()).map(crate::num::u32_sat);
        Ok(count.map(|c| match c {
            1 => "Mono".to_string(),
            2 => "Stereo".to_string(),
            n => format!("{n}ch"),
        }))
    }

    /// Whether mpv reports idle (nothing loaded); `true` when unknown.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn is_idle(&mut self) -> Result<bool, AudioError> {
        let data = self
            .send_command(vec![json!("get_property"), json!("idle-active")])
            .await?;
        Ok(data.and_then(|v| v.as_bool()).unwrap_or(true))
    }

    /// Sync teardown for Drop. No graceful quit IPC (would need async).
    fn shutdown_sync(&mut self) {
        if let Some(mut child) = self.process.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(h) = self.reader_handle.take() {
            h.abort();
        }
        self.writer = None;
        let _ = std::fs::remove_file(&self.socket_path);
        info!("MPV shut down");
    }

    /// Ask mpv to quit gracefully, then force-kill and clean up.
    ///
    /// # Errors
    /// Returns an `AudioError` if the mpv IPC command fails.
    pub async fn quit(&mut self) -> Result<(), AudioError> {
        if self.writer.is_some() {
            let _ = self.send_command(vec![json!("quit")]).await;
        }
        self.shutdown_sync();
        Ok(())
    }
}

impl Drop for MpvController {
    fn drop(&mut self) {
        self.shutdown_sync();
    }
}

impl Default for MpvController {
    fn default() -> Self {
        Self::new()
    }
}

/// Demuxes responses to oneshots; forwards typed events to subscribers.
async fn reader_loop(
    mut reader: BufReader<OwnedReadHalf>,
    pending: PendingMap,
    events: tokio::sync::broadcast::Sender<MpvEventKind>,
) {
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) => {
                debug!("mpv reader: socket closed");
                break;
            }
            Ok(_) => {
                if let Ok(resp) = serde_json::from_str::<MpvResponse>(&line) {
                    if let Some(req_id) = resp.request_id {
                        let removed = pending.lock().await.remove(&req_id);
                        if let Some(tx) = removed {
                            let payload = if resp.error == "success" {
                                Ok(resp.data)
                            } else {
                                Err(AudioError::MpvIpc(resp.error))
                            };
                            let _ = tx.send(payload);
                            continue;
                        }
                    }
                }
                if let Ok(event) = serde_json::from_str::<MpvEvent>(&line) {
                    trace!("MPV event: {:?}", event);
                    let kind = classify_event(&event);
                    let _ = events.send(kind);
                }
            }
            Err(e) => {
                debug!("mpv reader: read error: {}", e);
                break;
            }
        }
    }
}

fn classify_event(ev: &MpvEvent) -> MpvEventKind {
    match ev.event.as_str() {
        "end-file" => MpvEventKind::EndFile {
            reason: ev.reason.clone().unwrap_or_else(|| "unknown".into()),
            file_error: ev.file_error.clone(),
        },
        "start-file" => MpvEventKind::StartFile,
        "file-loaded" => MpvEventKind::FileLoaded,
        other => MpvEventKind::Other(other.to_string()),
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;

    /// Arbitrary bytes must never panic either reply parser.
    #[test]
    fn fuzz_mpv_reply_never_panics() {
        bolero::check!().with_type::<Vec<u8>>().for_each(|input| {
            let _ = serde_json::from_slice::<MpvResponse>(input);
            let _ = serde_json::from_slice::<MpvEvent>(input);
        });
    }
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn parses_standard_property_string() {
        assert_eq!(parse_mpv_version("mpv 0.41.0"), Some((0, 41)));
        assert_eq!(parse_mpv_version("mpv 0.35.1"), Some((0, 35)));
    }

    #[test]
    fn parses_dashed_and_suffixed_forms() {
        assert_eq!(parse_mpv_version("mpv-0.38.0-dirty"), Some((0, 38)));
        assert_eq!(parse_mpv_version("0.37.0"), Some((0, 37)));
    }

    #[test]
    fn unparseable_is_none() {
        assert_eq!(parse_mpv_version(""), None);
        assert_eq!(parse_mpv_version("mpv"), None);
        assert_eq!(parse_mpv_version("v0"), None);
    }

    #[test]
    fn replay_gain_args_follow_the_stored_setting() {
        let mut c = MpvController::with_socket_path(std::path::PathBuf::from("/tmp/x.sock"));
        assert_eq!(
            c.replay_gain_args(),
            [
                "--replaygain=no",
                "--replaygain-preamp=0",
                "--replaygain-clip=no"
            ]
        );
        c.replay_gain = (ReplayGainMode::Album, -4);
        assert_eq!(
            c.replay_gain_args(),
            [
                "--replaygain=album",
                "--replaygain-preamp=-4",
                "--replaygain-clip=no"
            ]
        );
        c.replay_gain = (ReplayGainMode::Track, 100);
        assert_eq!(c.replay_gain_args()[1], "--replaygain-preamp=15");
    }

    #[tokio::test]
    async fn set_replay_gain_while_stopped_only_stores_the_clamped_value() -> Result<(), AudioError>
    {
        let mut c = MpvController::with_socket_path(std::path::PathBuf::from("/tmp/x.sock"));
        c.set_replay_gain(ReplayGainMode::Track, -99).await?;
        assert_eq!(c.replay_gain, (ReplayGainMode::Track, -15));
        Ok(())
    }

    #[test]
    fn supports_index_gates_at_0_38() {
        let mut c = MpvController::with_socket_path(std::path::PathBuf::from("/tmp/x.sock"));
        assert!(
            c.supports_loadfile_index(),
            "unknown version assumed capable"
        );
        c.mpv_version = Some((0, 37));
        assert!(!c.supports_loadfile_index());
        c.mpv_version = Some((0, 38));
        assert!(c.supports_loadfile_index());
        c.mpv_version = Some((0, 41));
        assert!(c.supports_loadfile_index());
    }
}
