//! Daemon-owned state: queue, now-playing, library cache, config.

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::daemon::library::LibraryCache;
use crate::subsonic::models::Child;

/// Complete daemon-side state, snapshotted to clients over IPC.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct DaemonState {
    /// Persisted configuration.
    pub config: Config,
    /// Current track and playback status.
    pub now_playing: NowPlaying,
    /// Play queue, history included.
    pub queue: Vec<Child>,
    /// Index of the playing entry in `queue`, if any.
    pub queue_position: Option<usize>,
    /// Cached library data fetched from the server.
    pub library: LibraryCache,
    /// `(major, minor)` of the mpv driving playback; `None` until probed.
    /// Set in [`crate::daemon::core::DaemonCore::snapshot`], not stored state.
    pub mpv_version: Option<(u16, u16)>,
    /// Config file the daemon reads and saves. Set in `snapshot`, like `mpv_version`.
    pub config_path: Option<std::path::PathBuf>,
}

impl DaemonState {
    /// Fresh state carrying `config`, everything else default.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config,
            ..Default::default()
        }
    }

    /// Song at the current queue position, if any.
    #[must_use]
    pub fn current_song(&self) -> Option<&Child> {
        self.queue_position.and_then(|pos| self.queue.get(pos))
    }

    /// Set `rating` on every cached copy of song `id`.
    pub fn set_song_rating(&mut self, id: &str, rating: Option<u8>) {
        let lib = &mut self.library;
        let lists = [
            &mut self.queue,
            &mut lib.random_songs,
            &mut lib.starred_songs,
        ]
        .into_iter()
        .chain(lib.album_songs_cache.values_mut())
        .chain(lib.playlist_songs_cache.values_mut());
        for song in lists.flatten().filter(|s| s.id == id) {
            song.user_rating = rating;
        }
        if let Some(np) = self.now_playing.song.as_mut().filter(|s| s.id == id) {
            np.user_rating = rating;
        }
    }
}

/// Coarse playback status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlaybackState {
    /// Nothing loaded.
    #[default]
    Stopped,
    /// Audio is playing.
    Playing,
    /// A track is loaded but paused.
    Paused,
}

/// Current track plus live playback properties.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NowPlaying {
    /// Loaded song, if any.
    pub song: Option<Child>,
    /// Playing / paused / stopped.
    pub state: PlaybackState,
    /// Playback position in seconds.
    pub position: f64,
    /// Track duration in seconds.
    pub duration: f64,
    /// Decoded sample rate in Hz.
    pub sample_rate: Option<u32>,
    /// Decoded bit depth.
    pub bit_depth: Option<u32>,
    /// Raw mpv audio format string.
    pub format: Option<String>,
    /// "Stereo", "Mono", "5.1ch", etc.
    pub channels: Option<String>,
    /// Codec of the playing file or stream as mpv names it, e.g. `"flac"`,
    /// `"mp3"`, `"opus"` (`audio-codec-name`); `None` until probed.
    #[serde(default)]
    pub codec: Option<String>,
    /// Encoded bitrate in kbit/s as mpv measures it (`audio-bitrate`, varies
    /// over time for VBR); `None` until mpv has an estimate.
    #[serde(default)]
    pub bitrate_kbps: Option<u32>,
    /// Network read speed into mpv's cache in bytes/s (`cache-speed`); `None`
    /// when not reading from the network (paused, or the file is fully cached).
    #[serde(default)]
    pub download_bps: Option<u64>,
}

impl NowPlaying {
    /// Position as a fraction of duration, clamped to `0.0..=1.0`. Returns `0.0` when duration is non-positive so callers never divide-by-zero or render negative progress.
    ///
    /// ```
    /// use ferrosonic::daemon::state::NowPlaying;
    /// let mut np = NowPlaying::default();
    /// np.duration = 100.0;
    /// np.position = 25.0;
    /// assert!((np.progress_percent() - 0.25).abs() < 1e-9);
    /// np.duration = 0.0;
    /// assert_eq!(np.progress_percent(), 0.0);
    /// ```
    #[must_use]
    pub fn progress_percent(&self) -> f64 {
        if self.duration > 0.0 {
            (self.position / self.duration).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Current position formatted `MM:SS` (or `HH:MM:SS` if at least one hour).
    ///
    /// ```
    /// use ferrosonic::daemon::state::NowPlaying;
    /// let mut np = NowPlaying::default();
    /// np.position = 65.0;
    /// assert_eq!(np.format_position(), "01:05");
    /// ```
    #[must_use]
    pub fn format_position(&self) -> String {
        format_duration(self.position)
    }

    /// Track duration formatted `MM:SS` (or `HH:MM:SS` if at least one hour).
    ///
    /// ```
    /// use ferrosonic::daemon::state::NowPlaying;
    /// let mut np = NowPlaying::default();
    /// np.duration = 3665.0;
    /// assert_eq!(np.format_duration(), "01:01:05");
    /// ```
    #[must_use]
    pub fn format_duration(&self) -> String {
        format_duration(self.duration)
    }
}

impl DaemonState {
    /// Add `songs` at the end of the queue. Returns whether they are next up,
    /// so a preload of the old next track is stale.
    pub(crate) fn append(&mut self, songs: Vec<Child>) -> bool {
        let old_len = self.queue.len();
        self.queue.extend(songs);
        self.queue_position.is_some_and(|cur| cur + 1 == old_len)
    }

    /// Insert `songs` behind row `pos`, and keep the playing song playing.
    /// Returns whether they are next up, as `append` does.
    pub(crate) fn insert_after(&mut self, pos: usize, songs: Vec<Child>) -> bool {
        let at = (pos + 1).min(self.queue.len());
        let count = songs.len();
        self.queue.splice(at..at, songs);
        let playing = self.queue_position;
        if let Some(cur) = playing.filter(|&cur| at <= cur) {
            self.queue_position = Some(cur + count);
        }
        playing.is_some_and(|cur| at == cur + 1)
    }
}

impl NowPlaying {
    /// Store what mpv decodes: sample rate, bit depth, format and channels.
    pub(crate) fn set_audio(&mut self, rate: u32, (depth, format, channels): AudioDetails) {
        self.sample_rate = Some(rate);
        self.bit_depth = depth;
        self.format = format;
        self.channels = channels;
    }
}

/// Bit depth, sample format and channel layout, as far as mpv knows them.
pub(crate) type AudioDetails = (Option<u32>, Option<String>, Option<String>);

/// Format `seconds` as `MM:SS` under one hour, `HH:MM:SS` at one hour or above. Fractional seconds are truncated.
///
/// ```
/// use ferrosonic::daemon::state::format_duration;
/// assert_eq!(format_duration(59.9), "00:59");
/// assert_eq!(format_duration(125.0), "02:05");
/// assert_eq!(format_duration(3600.0), "01:00:00");
/// ```
#[must_use]
pub fn format_duration(seconds: f64) -> String {
    let total_secs = crate::num::whole(seconds);
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;

    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}
