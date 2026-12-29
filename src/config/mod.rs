//! Persisted TOML configuration: load/save, password resolution, repeat mode.

/// Well-known config and data directory paths.
pub mod paths;

use serde::{Deserialize, Serialize};
use std::path::Path;
use tracing::{debug, info, warn};

use crate::error::ConfigError;
use crate::io_util::atomic_write_bytes_private;
use crate::secret::{serialize_revealed, Secret};

/// All top-level TOML keys we expect. Anything not in this list is
/// warned on load so a typo like `RepeateMode` is visible instead of
/// silently reverting to the default.
pub const KNOWN_CONFIG_KEYS: &[&str] = &[
    "BaseURL",
    "Username",
    "Password",
    "PasswordFile",
    "PasswordEval",
    "PasswordKeyring",
    "Theme",
    "Cava",
    "CavaSize",
    "CavaBands",
    "CavaLowFreq",
    "CavaHighFreq",
    "CavaAxes",
    "CavaColors",
    "CavaBarWidth",
    "CavaBarSpacing",
    "CavaOrientation",
    "CavaStereo",
    "CavaReverse",
    "CavaFramerate",
    "CavaAutosens",
    "CavaSensitivity",
    "CavaNoiseReduction",
    "CavaMonstercat",
    "CavaWaves",
    "ConfigVersion",
    "Daemon",
    "AutoContinue",
    "RepeatMode",
    "CoverArt",
    "CoverArtSize",
    "Scrobble",
    "Notifications",
    "RateSwitchDelayMs",
    "Volume",
    "ReplayGain",
    "ReplayGainPreamp",
    "MusicFolderId",
    "MusicFolderChosen",
    "QueueFilterEnabled",
    "QueueFilter",
    "keys",
];

/// Current `ConfigVersion`, written on every save.
pub const CONFIG_VERSION: u32 = 1;

/// A command run to obtain the password: a shell string or an argv array.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum PasswordEval {
    /// Run via `sh -c`; the shell expands env vars, `~`, and pipes.
    Shell(String),
    /// Direct exec of `[program, args...]`; no shell involved.
    Argv(Vec<String>),
}

/// One `[keys]` entry: a key string or a list of key strings.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum KeyValue {
    /// A single key, for example `"l"`.
    One(String),
    /// Several keys for one action, for example `["l", "ctrl+n"]`.
    Many(Vec<String>),
    /// Any other TOML value; kept so the file loads, then warned about and ignored.
    Other(toml::Value),
}

/// The `[keys]` table: action name to key string(s).
pub type KeysConfig = std::collections::BTreeMap<String, KeyValue>;

/// User configuration, persisted as TOML at the path from [`paths::config_file`].
#[derive(Clone, Serialize, Deserialize, Debug)]
// Each bool is an independent persisted TOML setting key; an enum would not serialize as separate keys.
#[allow(clippy::struct_excessive_bools)]
pub struct Config {
    /// Subsonic server base URL, scheme included.
    #[serde(rename = "BaseURL", default)]
    pub base_url: String,

    /// Subsonic account username.
    #[serde(rename = "Username", default)]
    pub username: String,

    /// Resolved at load-time from env, `PasswordEval`, `PasswordFile`, then this inline value. Secret masks Debug + Serialize so accidental log/wire paths emit "***"; `save_to_file` routes through `ConfigOnDisk` which writes the real value.
    #[serde(rename = "Password", default)]
    pub password: Secret,

    /// Inline password from the file while `FERROSONIC_PASSWORD` overrides it:
    /// `Some` means `password` came from the environment and must never be saved.
    #[serde(skip)]
    pub env_shadowed_password: Option<Secret>,

    /// Path of a file holding the password; takes priority over the inline value.
    #[serde(
        rename = "PasswordFile",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub password_file: Option<String>,

    /// Command whose stdout is the password; takes priority over `PasswordFile`
    /// and the inline value, but not the `FERROSONIC_PASSWORD` env var. Must be
    /// non-interactive: the daemon runs it without a terminal.
    #[serde(
        rename = "PasswordEval",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub password_eval: Option<PasswordEval>,

    /// True when the password lives in the OS keychain, keyed by `base_url` +
    /// `username`. Resolved after `PasswordFile` and before the inline value.
    /// When set, no plaintext password is written to the config file.
    #[serde(rename = "PasswordKeyring", default)]
    pub password_keyring: bool,

    /// Active theme name; empty selects the built-in default.
    #[serde(rename = "Theme", default)]
    pub theme: String,

    /// Whether the cava visualizer is enabled.
    #[serde(rename = "Cava", default)]
    pub cava: bool,

    /// Cava visualizer height in rows.
    #[serde(rename = "CavaSize", default = "Config::default_cava_size")]
    pub cava_size: u8,

    /// Visualiser settings changed in ferrosonic; an absent key follows the user's cava config.
    #[serde(flatten)]
    pub cava_overrides: crate::cava_view::CavaView,

    /// Layout of this file; 0 (absent) predates cava overrides. See [`CONFIG_VERSION`].
    #[serde(rename = "ConfigVersion", default)]
    pub config_version: u32,

    /// `false` forces standalone mode on next launch.
    #[serde(rename = "Daemon", default = "Config::default_daemon")]
    pub daemon: bool,

    /// Auto-continue with random songs when the queue ends.
    #[serde(rename = "AutoContinue", default)]
    pub auto_continue: bool,

    /// Queue repeat mode.
    #[serde(rename = "RepeatMode", default)]
    pub repeat_mode: RepeatMode,

    /// Whether cover art rendering is enabled.
    #[serde(rename = "CoverArt", default)]
    pub cover_art: bool,

    /// Total height of the now-playing section in rows when cover art
    /// is visible. Range 8..=24, step 2. The art height is this minus
    /// 3 (2 border rows + 1 progress bar row).
    #[serde(rename = "CoverArtSize", default = "Config::default_cover_art_size")]
    pub cover_art_size: u8,

    /// Report plays to the server (scrobble / playbackReport). On by default.
    #[serde(rename = "Scrobble", default = "Config::default_scrobble")]
    pub scrobble: bool,

    /// Show a desktop notification on track change (Linux D-Bus). On by default.
    #[serde(rename = "Notifications", default = "Config::default_notifications")]
    pub notifications: bool,

    /// Milliseconds to hold the track paused after re-clocking the audio
    /// device so the `PipeWire` rate switch lands in silence, not in the
    /// first frames of music. Device-dependent; raise for DACs that
    /// re-lock slowly. Only applied when the rate actually changes.
    #[serde(
        rename = "RateSwitchDelayMs",
        default = "Config::default_rate_switch_delay_ms"
    )]
    pub rate_switch_delay_ms: u32,

    /// Playback volume in percent (0-100), applied to mpv's software volume
    /// at daemon start and on every change from the TUI. 100 = unity gain
    /// (bit-perfect); anything lower is digital attenuation.
    #[serde(rename = "Volume", default = "Config::default_volume")]
    pub volume: u8,

    /// Loudness normalisation from the replay gain tags: `Off`, per `Track` or per `Album`.
    #[serde(rename = "ReplayGain", default)]
    pub replay_gain: ReplayGainMode,

    /// Gain in dB added on top of the replay gain adjustment, within
    /// [`REPLAY_GAIN_PREAMP_MIN`, `REPLAY_GAIN_PREAMP_MAX`].
    #[serde(rename = "ReplayGainPreamp", default)]
    pub replay_gain_preamp: i8,

    /// Library to browse and play from (`musicFolderId`); `None` = all.
    #[serde(rename = "MusicFolderId", default)]
    pub music_folder_id: Option<i64>,

    /// True once the user has picked a library; until then the daemon defaults
    /// to the server's first (default) library rather than all libraries.
    #[serde(rename = "MusicFolderChosen", default)]
    pub music_folder_chosen: bool,

    /// Master switch for `queue_filter`; the rules stay in the file when off.
    #[serde(
        rename = "QueueFilterEnabled",
        default = "Config::default_queue_filter_enabled"
    )]
    pub queue_filter_enabled: bool,

    /// Exclusion rules, one per entry (`rating <= 1`, `genre = Podcast`, ...;
    /// see [`crate::queue_filter::Rule`]). A song matching any rule is kept
    /// out of bulk queue adds.
    #[serde(rename = "QueueFilter", default)]
    pub queue_filter: Vec<String>,

    /// Key bindings from the `[keys]` table; empty means every default.
    #[serde(rename = "keys", default, skip_serializing_if = "KeysConfig::is_empty")]
    pub keys: KeysConfig,
}

// Serialization mirror of Config; same independent TOML setting keys.
#[derive(Serialize)]
#[allow(clippy::struct_excessive_bools)]
struct ConfigOnDisk<'a> {
    #[serde(rename = "BaseURL")]
    base_url: &'a str,
    #[serde(rename = "Username")]
    username: &'a str,
    #[serde(rename = "Password", skip_serializing_if = "Option::is_none")]
    password: Option<RevealedSecret<'a>>,
    #[serde(rename = "PasswordFile", skip_serializing_if = "Option::is_none")]
    password_file: Option<&'a str>,
    #[serde(rename = "PasswordEval", skip_serializing_if = "Option::is_none")]
    password_eval: Option<&'a PasswordEval>,
    #[serde(rename = "PasswordKeyring", skip_serializing_if = "std::ops::Not::not")]
    password_keyring: bool,
    #[serde(rename = "Theme")]
    theme: &'a str,
    #[serde(rename = "Cava")]
    cava: bool,
    #[serde(rename = "CavaSize")]
    cava_size: u8,
    #[serde(flatten)]
    cava_overrides: crate::cava_view::CavaView,
    #[serde(rename = "ConfigVersion")]
    config_version: u32,
    #[serde(rename = "Daemon")]
    daemon: bool,
    #[serde(rename = "AutoContinue")]
    auto_continue: bool,
    #[serde(rename = "RepeatMode")]
    repeat_mode: RepeatMode,
    #[serde(rename = "CoverArt")]
    cover_art: bool,
    #[serde(rename = "CoverArtSize")]
    cover_art_size: u8,
    #[serde(rename = "Scrobble")]
    scrobble: bool,
    #[serde(rename = "Notifications")]
    notifications: bool,
    #[serde(rename = "RateSwitchDelayMs")]
    rate_switch_delay_ms: u32,
    #[serde(rename = "Volume")]
    volume: u8,
    #[serde(rename = "ReplayGain")]
    replay_gain: ReplayGainMode,
    #[serde(rename = "ReplayGainPreamp")]
    replay_gain_preamp: i8,
    #[serde(rename = "MusicFolderId", skip_serializing_if = "Option::is_none")]
    music_folder_id: Option<i64>,
    #[serde(
        rename = "MusicFolderChosen",
        skip_serializing_if = "std::ops::Not::not"
    )]
    music_folder_chosen: bool,
    #[serde(rename = "QueueFilterEnabled")]
    queue_filter_enabled: bool,
    #[serde(rename = "QueueFilter", skip_serializing_if = "<[String]>::is_empty")]
    queue_filter: &'a [String],
    // Last: TOML needs tables after every plain value.
    #[serde(rename = "keys", skip_serializing_if = "KeysConfig::is_empty")]
    keys: &'a KeysConfig,
}

// Serializes the revealed secret. Replaces a serialize_with fn whose
// &Option<&Secret> tripped ref_option_ref in serde's generated wrapper.
struct RevealedSecret<'a>(&'a Secret);

impl serde::Serialize for RevealedSecret<'_> {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        serialize_revealed(self.0, ser)
    }
}

impl Config {
    fn as_on_disk(&self) -> ConfigOnDisk<'_> {
        let pw_file_set = self.password_file.as_ref().is_some_and(|s| !s.is_empty());
        // The secret lives outside the file when a PasswordFile, PasswordEval,
        // or the OS keychain holds it; do not write the plaintext back inline.
        let secret_external = pw_file_set || self.password_eval.is_some() || self.password_keyring;
        let inline = self
            .env_shadowed_password
            .as_ref()
            .unwrap_or(&self.password);
        ConfigOnDisk {
            base_url: &self.base_url,
            username: &self.username,
            password: if secret_external || inline.is_empty() {
                None
            } else {
                Some(RevealedSecret(inline))
            },
            password_file: self.password_file.as_deref(),
            password_eval: self.password_eval.as_ref(),
            password_keyring: self.password_keyring,
            theme: &self.theme,
            cava: self.cava,
            cava_size: self.cava_size,
            cava_overrides: self.cava_overrides,
            // A file from a newer ferrosonic keeps its version.
            config_version: self.config_version.max(CONFIG_VERSION),
            daemon: self.daemon,
            auto_continue: self.auto_continue,
            repeat_mode: self.repeat_mode,
            cover_art: self.cover_art,
            cover_art_size: self.cover_art_size,
            scrobble: self.scrobble,
            notifications: self.notifications,
            rate_switch_delay_ms: self.rate_switch_delay_ms,
            volume: self.volume,
            replay_gain: self.replay_gain,
            replay_gain_preamp: self.replay_gain_preamp,
            music_folder_id: self.music_folder_id,
            music_folder_chosen: self.music_folder_chosen,
            queue_filter_enabled: self.queue_filter_enabled,
            queue_filter: &self.queue_filter,
            keys: &self.keys,
        }
    }
}

/// Bring `doc` up to `new` for each key that differs from `old` or is in `always`.
fn copy_changed_keys(
    doc: &mut toml_edit::DocumentMut,
    old: &toml_edit::DocumentMut,
    new: &toml_edit::DocumentMut,
    always: &[&str],
) {
    let text = |item: Option<&toml_edit::Item>| item.map(ToString::to_string);
    for key in KNOWN_CONFIG_KEYS {
        let item = new.get(key);
        if text(item) == text(old.get(key)) && !always.contains(key) {
            continue;
        }
        let Some(mut item) = item.cloned() else {
            doc.remove(key);
            continue;
        };
        // The decor holds a comment at the end of the line.
        if let (Some(value), Some(had)) = (
            item.as_value_mut(),
            doc.get(key).and_then(toml_edit::Item::as_value),
        ) {
            *value.decor_mut() = had.decor().clone();
        }
        doc.insert(key, item);
    }
}

/// Lowest replay gain preamp in dB.
pub const REPLAY_GAIN_PREAMP_MIN: i8 = -15;
/// Highest replay gain preamp in dB.
pub const REPLAY_GAIN_PREAMP_MAX: i8 = 15;

/// Clamp a replay gain preamp to its supported range.
#[must_use]
pub fn clamp_replay_gain_preamp(db: i8) -> i8 {
    db.clamp(REPLAY_GAIN_PREAMP_MIN, REPLAY_GAIN_PREAMP_MAX)
}

/// Which replay gain tag mpv applies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplayGainMode {
    /// No loudness adjustment; bit-perfect output.
    #[default]
    Off,
    /// Normalise each track on its own.
    Track,
    /// Keep the loudness relation between tracks of one album.
    Album,
}

impl ReplayGainMode {
    /// Lowercase label shown in the settings page.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Track => "track",
            Self::Album => "album",
        }
    }

    /// The value of mpv's `replaygain` option for this mode.
    #[must_use]
    pub const fn mpv_value(self) -> &'static str {
        match self {
            Self::Off => "no",
            Self::Track => "track",
            Self::Album => "album",
        }
    }

    /// Step through `Off -> Track -> Album -> Off` for UI cycling.
    ///
    /// ```
    /// use ferrosonic::config::ReplayGainMode;
    /// assert_eq!(ReplayGainMode::Off.cycle(), ReplayGainMode::Track);
    /// assert_eq!(ReplayGainMode::Track.cycle(), ReplayGainMode::Album);
    /// assert_eq!(ReplayGainMode::Album.cycle(), ReplayGainMode::Off);
    /// ```
    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::Off => Self::Track,
            Self::Track => Self::Album,
            Self::Album => Self::Off,
        }
    }

    /// Step backwards through the same ring as [`cycle`](Self::cycle).
    ///
    /// ```
    /// use ferrosonic::config::ReplayGainMode;
    /// assert_eq!(ReplayGainMode::Off.cycle_back(), ReplayGainMode::Album);
    /// assert_eq!(ReplayGainMode::Album.cycle_back(), ReplayGainMode::Track);
    /// ```
    #[must_use]
    pub const fn cycle_back(self) -> Self {
        match self {
            Self::Off => Self::Album,
            Self::Track => Self::Off,
            Self::Album => Self::Track,
        }
    }
}

/// Queue repeat behavior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepeatMode {
    /// Stop at the end of the queue.
    #[default]
    Off,
    /// Repeat the current track.
    One,
    /// Wrap to the start at the end of the queue.
    All,
}

impl RepeatMode {
    /// Lowercase label shown in the footer.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::One => "one",
            Self::All => "all",
        }
    }
    /// Step through `Off -> One -> All -> Off` for UI cycling.
    ///
    /// ```
    /// use ferrosonic::config::RepeatMode;
    /// assert_eq!(RepeatMode::Off.cycle(), RepeatMode::One);
    /// assert_eq!(RepeatMode::One.cycle(), RepeatMode::All);
    /// assert_eq!(RepeatMode::All.cycle(), RepeatMode::Off);
    /// ```
    #[must_use]
    pub const fn cycle(self) -> Self {
        match self {
            Self::Off => Self::One,
            Self::One => Self::All,
            Self::All => Self::Off,
        }
    }
    /// Auto-advance: `One` repeats current, `All` wraps, `Off` returns `None` at the end (caller handles auto-continue / stop).
    ///
    /// ```
    /// use ferrosonic::config::RepeatMode;
    /// assert_eq!(RepeatMode::One.next_auto(2, 5), Some(2));
    /// assert_eq!(RepeatMode::All.next_auto(4, 5), Some(0));
    /// assert_eq!(RepeatMode::Off.next_auto(4, 5), None);
    /// ```
    #[must_use]
    pub const fn next_auto(self, current: usize, queue_len: usize) -> Option<usize> {
        if queue_len == 0 {
            return None;
        }
        match self {
            Self::One => Some(current),
            Self::All => Some((current + 1) % queue_len),
            Self::Off => {
                if current + 1 < queue_len {
                    Some(current + 1)
                } else {
                    None
                }
            }
        }
    }
    /// Manual skip: `One` is ignored - user wants to move.
    ///
    /// ```
    /// use ferrosonic::config::RepeatMode;
    /// assert_eq!(RepeatMode::One.next_manual(4, 5), Some(0));
    /// assert_eq!(RepeatMode::All.next_manual(0, 3), Some(1));
    /// assert_eq!(RepeatMode::Off.next_manual(2, 3), None);
    /// ```
    #[must_use]
    pub const fn next_manual(self, current: usize, queue_len: usize) -> Option<usize> {
        if queue_len == 0 {
            return None;
        }
        match self {
            Self::All | Self::One => Some((current + 1) % queue_len),
            Self::Off => {
                if current + 1 < queue_len {
                    Some(current + 1)
                } else {
                    None
                }
            }
        }
    }
    /// Manual prev from position 0: `All`/`One` wrap to last track, `Off` returns `None` (caller restarts current).
    ///
    /// ```
    /// use ferrosonic::config::RepeatMode;
    /// assert_eq!(RepeatMode::All.prev_wrap(5), Some(4));
    /// assert_eq!(RepeatMode::One.prev_wrap(5), Some(4));
    /// assert_eq!(RepeatMode::Off.prev_wrap(5), None);
    /// ```
    #[must_use]
    pub const fn prev_wrap(self, queue_len: usize) -> Option<usize> {
        if queue_len == 0 {
            return None;
        }
        match self {
            Self::All | Self::One => Some(queue_len - 1),
            Self::Off => None,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            username: String::new(),
            password: Secret::new(),
            env_shadowed_password: None,
            password_file: None,
            theme: String::new(),
            cava: false,
            cava_size: Self::default_cava_size(),
            cava_overrides: crate::cava_view::CavaView::default(),
            config_version: CONFIG_VERSION,
            daemon: Self::default_daemon(),
            auto_continue: false,
            repeat_mode: RepeatMode::Off,
            cover_art: false,
            cover_art_size: Self::default_cover_art_size(),
            scrobble: Self::default_scrobble(),
            notifications: Self::default_notifications(),
            rate_switch_delay_ms: Self::default_rate_switch_delay_ms(),
            volume: Self::default_volume(),
            replay_gain: ReplayGainMode::Off,
            replay_gain_preamp: 0,
            music_folder_id: None,
            music_folder_chosen: false,
            keys: KeysConfig::new(),
            password_eval: None,
            password_keyring: false,
            queue_filter_enabled: Self::default_queue_filter_enabled(),
            queue_filter: Vec::new(),
        }
    }
}

impl Config {
    const fn default_queue_filter_enabled() -> bool {
        true
    }

    /// The parsed `QueueFilter` rules, or none while `QueueFilterEnabled` is off.
    #[must_use]
    pub fn queue_rules(&self) -> Vec<crate::queue_filter::Rule> {
        if self.queue_filter_enabled {
            crate::queue_filter::parse_rules(&self.queue_filter)
        } else {
            Vec::new()
        }
    }

    const fn default_cava_size() -> u8 {
        40
    }

    /// The visualiser settings, clamped to supported values.
    #[must_use]
    pub fn cava_view(&self) -> crate::cava_view::CavaView {
        self.cava_overrides.clamped()
    }

    /// Version 0 files always held the band and frequency defaults, changed or
    /// not, so those exact values are not overrides.
    fn migrate(&mut self) {
        use crate::cava_view::CavaOption;
        if self.config_version >= CONFIG_VERSION {
            return;
        }
        for opt in [CavaOption::Bands, CavaOption::LowFreq, CavaOption::HighFreq] {
            if self.cava_overrides.get(opt) == Some(opt.default_value()) {
                self.cava_overrides.set(opt, None);
            }
        }
        self.config_version = CONFIG_VERSION;
    }

    const fn default_daemon() -> bool {
        true
    }

    const fn default_cover_art_size() -> u8 {
        16
    }

    const fn default_scrobble() -> bool {
        true
    }

    const fn default_notifications() -> bool {
        true
    }

    const fn default_rate_switch_delay_ms() -> u32 {
        500
    }

    const fn default_volume() -> u8 {
        100
    }

    /// Alias for [`Config::default`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Load from the default config path, falling back to defaults when absent.
    ///
    /// # Errors
    /// Returns a `ConfigError` if the file cannot be read, written, or parsed.
    pub fn load_default() -> Result<Self, ConfigError> {
        let path = paths::config_file().ok_or_else(|| ConfigError::NotFound {
            path: "default config location".to_string(),
        })?;

        if path.exists() {
            Self::load_from_file(&path)
        } else {
            info!("No config file found at {}, using defaults", path.display());
            Ok(Self::new())
        }
    }

    /// Resolves the password in priority order: `FERROSONIC_PASSWORD` env > `PasswordEval` > `PasswordFile` > OS keychain > inline.
    ///
    /// ```
    /// use ferrosonic::config::Config;
    /// use ferrosonic::io_util::atomic_write_bytes;
    /// let dir = tempfile::tempdir().unwrap();
    /// let p = dir.path().join("c.toml");
    /// atomic_write_bytes(&p, b"BaseURL = \"https://x\"\n").unwrap();
    /// let c = Config::load_from_file(&p).unwrap();
    /// assert_eq!(c.base_url, "https://x");
    /// ```
    ///
    /// # Errors
    /// Returns a `ConfigError` if the file cannot be read, written, or parsed.
    pub fn load_from_file(path: &Path) -> Result<Self, ConfigError> {
        debug!("Loading config from {}", path.display());

        if !path.exists() {
            return Err(ConfigError::NotFound {
                path: path.display().to_string(),
            });
        }

        let contents = std::fs::read_to_string(path)?;
        let mut config = Self::parse(&contents)?;
        config.migrate();
        config.resolve_password();
        for line in &config.queue_filter {
            if let Err(why) = crate::queue_filter::Rule::parse(line) {
                warn!("Ignoring QueueFilter rule {:?}: {}", line, why);
            }
        }
        // Warn on unknown top-level keys so typos like `RepeateMode`
        // don't silently revert to the default.
        if let Ok(val) = toml::from_str::<toml::Value>(&contents) {
            if let Some(table) = val.as_table() {
                for k in table.keys() {
                    if !KNOWN_CONFIG_KEYS.contains(&k.as_str()) {
                        warn!("Unknown config key: {} (typo? value ignored)", k);
                    }
                }
            }
        }

        debug!("Config loaded successfully");
        Ok(config)
    }

    /// Expand `~/` if present in a password-file path.
    ///
    /// ```
    /// use ferrosonic::config::Config;
    /// assert_eq!(Config::expand_tilde("/etc/passwd"), "/etc/passwd");
    /// assert_eq!(Config::expand_tilde(""), "");
    /// ```
    #[must_use]
    pub fn expand_tilde(path: &str) -> String {
        if let Some(rest) = path.strip_prefix("~/") {
            if let Ok(home) = std::env::var("HOME") {
                return format!("{home}/{rest}");
            }
        }
        path.to_string()
    }

    fn resolve_password(&mut self) {
        if let Ok(env) = std::env::var("FERROSONIC_PASSWORD") {
            if !env.is_empty() {
                debug!("Using password from FERROSONIC_PASSWORD env var");
                let inline = std::mem::replace(&mut self.password, Secret::from_string(env));
                self.env_shadowed_password = Some(inline);
                return;
            }
        }
        if let Some(eval) = self.password_eval.as_ref() {
            match run_password_eval(eval) {
                Ok(secret) => {
                    debug!("Using password from PasswordEval");
                    self.password = Secret::from_string(secret);
                }
                Err(e) => {
                    warn!("{e}; clearing inline password to avoid a stale credential");
                    self.password.clear();
                }
            }
            return;
        }
        if let Some(pf) = self.password_file.as_ref().filter(|s| !s.is_empty()) {
            let expanded = Self::expand_tilde(pf);
            match std::fs::read_to_string(&expanded) {
                Ok(mut contents) => {
                    use zeroize::Zeroize;
                    debug!("Using password from {}", expanded);
                    let secret = extract_secret_line(&contents);
                    contents.zeroize();
                    self.password = Secret::from_string(secret);
                }
                Err(e) => {
                    warn!(
                        "PasswordFile {} unreadable ({}); clearing inline password to avoid silent fallback to stale credentials",
                        expanded, e
                    );
                    self.password.clear();
                }
            }
            return;
        }
        if self.password_keyring {
            match crate::secret_store::retrieve(&self.base_url, &self.username) {
                Ok(Some(secret)) => {
                    debug!("Using password from the OS keychain");
                    self.password = secret;
                }
                Ok(None) => {
                    warn!("PasswordKeyring set but no entry in the OS keychain; clearing inline password to avoid a stale credential");
                    self.password.clear();
                }
                Err(e) => {
                    warn!("{e}; clearing inline password to avoid a stale credential");
                    self.password.clear();
                }
            }
        }
    }

    /// Save to the default config path.
    ///
    /// # Errors
    /// Returns a `ConfigError` if the file cannot be read, written, or parsed.
    pub fn save_default(&self) -> Result<(), ConfigError> {
        let path = paths::config_file().ok_or_else(|| ConfigError::NotFound {
            path: "default config location".to_string(),
        })?;

        self.save_to_file(&path)
    }

    /// Atomically write the config TOML; round-trips via `load_from_file`.
    ///
    /// ```
    /// use ferrosonic::config::Config;
    /// let dir = tempfile::tempdir().unwrap();
    /// let p = dir.path().join("c.toml");
    /// let mut c = Config::new();
    /// c.base_url = "https://x".into();
    /// c.save_to_file(&p).unwrap();
    /// assert_eq!(Config::load_from_file(&p).unwrap().base_url, "https://x");
    /// ```
    ///
    /// # Errors
    /// Returns a `ConfigError` if the file cannot be read, written, or parsed.
    pub fn save_to_file(&self, path: &Path) -> Result<(), ConfigError> {
        debug!("Saving config to {}", path.display());
        // ConfigOnDisk uses the real password and obeys password_file indirection so neither the redacted-serializer nor a caller mistake can leak or omit the secret.
        let contents = toml::to_string_pretty(&self.as_on_disk())?;
        // Owner-only: the file may hold an inline plaintext password.
        atomic_write_bytes_private(path, contents.as_bytes())?;
        info!("Config saved to {}", path.display());
        Ok(())
    }

    /// Save only what changed since `old`, plus the `always` keys, so edits made
    /// by hand to the rest of the config file stay. A file that does not parse is
    /// left alone.
    ///
    /// # Errors
    /// Returns a `ConfigError` if the file cannot be read, written, or parsed.
    pub fn save_changes(&self, old: &Self, always: &[&str]) -> Result<(), ConfigError> {
        let path = paths::config_file().ok_or_else(|| ConfigError::NotFound {
            path: "default config location".to_string(),
        })?;
        let contents = match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return self.save_to_file(&path),
            Err(e) => return Err(e.into()),
        };
        let mut file = Self::parse(&contents)?;
        let mut doc: toml_edit::DocumentMut = contents.parse()?;
        if file.config_version < CONFIG_VERSION {
            let before = file.on_disk_doc()?;
            file.migrate();
            copy_changed_keys(&mut doc, &before, &file.on_disk_doc()?, &["ConfigVersion"]);
        }
        copy_changed_keys(&mut doc, &old.on_disk_doc()?, &self.on_disk_doc()?, always);
        // Owner-only: the file may hold an inline plaintext password.
        atomic_write_bytes_private(&path, doc.to_string().as_bytes())?;
        info!("Config changes saved to {}", path.display());
        Ok(())
    }

    fn parse(contents: &str) -> Result<Self, ConfigError> {
        toml::from_str(contents).map_err(|e| ConfigError::Parse {
            line: e
                .span()
                .and_then(|span| contents.get(..span.start))
                .map_or(1, |before| before.matches('\n').count() + 1),
            message: e.message().to_string(),
        })
    }

    fn on_disk_doc(&self) -> Result<toml_edit::DocumentMut, ConfigError> {
        Ok(toml::to_string(&self.as_on_disk())?.parse()?)
    }

    /// True when `base_url`, username, and password are all non-empty.
    ///
    /// ```
    /// use ferrosonic::config::Config;
    /// use ferrosonic::secret::Secret;
    /// let mut c = Config::new();
    /// assert!(!c.is_configured());
    /// c.base_url = "https://x".into();
    /// c.username = "u".into();
    /// c.password = Secret::from("p");
    /// assert!(c.is_configured());
    /// ```
    #[must_use]
    pub fn is_configured(&self) -> bool {
        !self.base_url.is_empty() && !self.username.is_empty() && !self.password.is_empty()
    }

    /// The resolved password in plain text.
    #[must_use]
    pub fn password_str(&self) -> &str {
        self.password.reveal()
    }

    /// Reject empty or malformed `base_url`. Empty username/password warn only.
    ///
    /// ```
    /// use ferrosonic::config::Config;
    /// assert!(Config::new().validate().is_err());
    /// let mut c = Config::new();
    /// c.base_url = "https://x".into();
    /// assert!(c.validate().is_ok());
    /// ```
    ///
    /// # Errors
    /// Returns a `ConfigError` if the file cannot be read, written, or parsed.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.base_url.is_empty() {
            return Err(ConfigError::MissingField {
                field: "BaseURL".to_string(),
            });
        }

        if url::Url::parse(&self.base_url).is_err() {
            return Err(ConfigError::InvalidUrl {
                url: self.base_url.clone(),
            });
        }

        if self.username.is_empty() {
            warn!("Username is empty");
        }

        if self.password.is_empty() {
            warn!("Password is empty");
        }

        Ok(())
    }
}

/// Atomic password-file writer: temp + rename + 0600 + parent dir fsync.
/// The secret carried by a password source: the first line, minus a trailing
/// `\r`. Tolerates `pass`/`secret-tool` style output that appends metadata or a
/// newline; keeps the password verbatim otherwise (including trailing spaces).
fn extract_secret_line(raw: &str) -> String {
    raw.split('\n')
        .next()
        .unwrap_or("")
        .trim_end_matches('\r')
        .to_string()
}

/// Expand a leading `~/` and `$VAR` / `${VAR}` references for an argv argument.
/// The shell form does this itself; the argv form has no shell, so we do it.
fn expand_env_tilde(arg: &str) -> String {
    let expanded = Config::expand_tilde(arg);
    let bytes = expanded.as_bytes();
    let mut out = String::with_capacity(expanded.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' && i + 1 < bytes.len() {
            // Parser byte-range arithmetic; explicit Some/None arms clearer than map_or_else.
            #[allow(clippy::option_if_let_else)]
            let (name, next) = if bytes[i + 1] == b'{' {
                let end = expanded[i + 2..].find('}').map(|p| i + 2 + p);
                match end {
                    Some(e) => (&expanded[i + 2..e], e + 1),
                    None => (&expanded[(i + 1)..=i], i + 1),
                }
            } else {
                let mut e = i + 1;
                while e < bytes.len() && (bytes[e].is_ascii_alphanumeric() || bytes[e] == b'_') {
                    e += 1;
                }
                (&expanded[i + 1..e], e)
            };
            if name.is_empty() {
                out.push('$');
                i += 1;
            } else {
                out.push_str(&std::env::var(name).unwrap_or_default());
                i = next;
            }
        } else {
            out.push(expanded[i..].chars().next().unwrap_or('\0'));
            i += expanded[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

/// Run a `PasswordEval` command and return its secret. Headless-safe: no stdin,
/// own session (`setsid`), a 30s timeout, and a process-group kill on timeout so
/// a hung child (e.g. a `pinentry` with no terminal) cannot stall startup.
fn run_password_eval(eval: &PasswordEval) -> Result<String, String> {
    run_password_eval_timeout(eval, std::time::Duration::from_secs(30))
}

/// Read `pipe` to its end on a thread, passing on each chunk as it arrives.
fn drain_pipe<R: std::io::Read + Send + 'static>(
    mut pipe: R,
) -> std::sync::mpsc::Receiver<zeroize::Zeroizing<Vec<u8>>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = zeroize::Zeroizing::new([0u8; 4096]);
        while let Ok(n @ 1..) = pipe.read(&mut buf[..]) {
            if tx.send(zeroize::Zeroizing::new(buf[..n].to_vec())).is_err() {
                break;
            }
        }
    });
    rx
}

/// Gather what an exited command wrote. A background process it left behind can
/// hold the pipe open for good, so a quiet pipe counts as finished.
fn collect_pipe(
    rx: &std::sync::mpsc::Receiver<zeroize::Zeroizing<Vec<u8>>>,
    deadline: std::time::Instant,
) -> Vec<u8> {
    const QUIET: std::time::Duration = std::time::Duration::from_millis(500);
    let mut out = Vec::new();
    while let Ok(chunk) = rx.recv_timeout(QUIET) {
        out.extend_from_slice(&chunk);
        if std::time::Instant::now() >= deadline {
            break;
        }
    }
    out
}

fn run_password_eval_timeout(
    eval: &PasswordEval,
    timeout: std::time::Duration,
) -> Result<String, String> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use zeroize::Zeroize;

    let mut cmd = match eval {
        PasswordEval::Shell(s) => {
            let mut c = Command::new("sh");
            c.arg("-c").arg(s);
            c
        }
        PasswordEval::Argv(parts) => {
            let Some((prog, args)) = parts.split_first() else {
                return Err("PasswordEval array is empty".to_string());
            };
            let mut c = Command::new(expand_env_tilde(prog));
            for a in args {
                c.arg(expand_env_tilde(a));
            }
            c
        }
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: setsid is async-signal-safe; new session enables a group kill.
    unsafe {
        cmd.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("PasswordEval failed to start: {e}"))?;
    let pid: libc::pid_t = crate::num::i32_sat(child.id());
    let stdout = child.stdout.take().ok_or("PasswordEval: no stdout pipe")?;
    let stderr = child.stderr.take().ok_or("PasswordEval: no stderr pipe")?;

    // Drain both pipes in threads so a child writing past the pipe buffer cannot
    // deadlock against the timeout wait.
    let out_rx = drain_pipe(stdout);
    let err_rx = drain_pipe(stderr);

    // This thread is the sole owner and reaper of `child`, so a timeout kill
    // always targets the still-live child's process group (no reused-PID race).
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    // SAFETY: child not yet reaped; pid is its group leader.
                    unsafe {
                        libc::kill(-pid, libc::SIGKILL);
                    }
                    let _ = child.wait();
                    return Err("PasswordEval timed out".to_string());
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(e) => return Err(format!("PasswordEval wait failed: {e}")),
        }
    };

    let mut out_bytes = collect_pipe(&out_rx, deadline);
    let err_bytes = collect_pipe(&err_rx, deadline);
    let stderr_text = String::from_utf8_lossy(&err_bytes);
    if !status.success() {
        out_bytes.zeroize();
        let code = status
            .code()
            .map_or_else(|| "signal".to_string(), |c| c.to_string());
        let detail = stderr_text.trim();
        return Err(format!("PasswordEval exited {code}: {detail}"));
    }
    let mut raw = String::from_utf8_lossy(&out_bytes).into_owned();
    out_bytes.zeroize();
    let secret = extract_secret_line(&raw);
    raw.zeroize();
    if secret.is_empty() {
        return Err("PasswordEval produced no output".to_string());
    }
    Ok(secret)
}

/// Write `password` to the `PasswordFile` at `path` (tilde-expanded), owner-only
/// (`0o600`), via temp + rename so a concurrent read never sees a partial file.
///
/// # Errors
/// Returns an [`std::io::Error`] if the directory, write, or rename fails.
pub fn write_password_file_atomic(path: &str, password: &Secret) -> std::io::Result<()> {
    let expanded = Config::expand_tilde(path);
    let mut body = zeroize::Zeroizing::new(password.reveal_bytes().to_vec());
    body.push(b'\n');
    atomic_write_bytes_private(Path::new(&expanded), &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cava_view::CavaView;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn every_serialized_config_key_is_known() {
        let c = Config {
            base_url: "https://x".into(),
            username: "u".into(),
            password: "p".into(),
            ..Default::default()
        };
        let toml = toml::to_string(&c.as_on_disk()).expect("serialize config");
        for line in toml.lines() {
            if let Some(key) = line.split('=').next().map(str::trim) {
                if key.is_empty() {
                    continue;
                }
                assert!(
                    KNOWN_CONFIG_KEYS.contains(&key),
                    "config key {key:?} is serialized but missing from KNOWN_CONFIG_KEYS; \
                     add it or it warns as unknown on load"
                );
            }
        }
    }

    #[test]
    fn extract_secret_line_takes_first_line_keeps_trailing_space() {
        assert_eq!(extract_secret_line("pw\n"), "pw");
        assert_eq!(extract_secret_line("pw\r\n"), "pw");
        assert_eq!(extract_secret_line("pw\nmeta\nmore"), "pw");
        assert_eq!(extract_secret_line("pw with space "), "pw with space ");
        assert_eq!(extract_secret_line(""), "");
    }

    #[test]
    fn expand_env_tilde_expands_vars() {
        std::env::set_var("FERRO_TEST_X", "hunter2");
        assert_eq!(expand_env_tilde("$FERRO_TEST_X"), "hunter2");
        assert_eq!(expand_env_tilde("${FERRO_TEST_X}-x"), "hunter2-x");
        assert_eq!(expand_env_tilde("literal"), "literal");
    }

    #[test]
    fn password_eval_shell_form_captures_first_line() {
        let r = run_password_eval(&PasswordEval::Shell("printf 'navipass\\nmeta'".into()));
        assert_eq!(r, Ok("navipass".to_string()));
    }

    #[test]
    fn password_eval_argv_form_expands_env() {
        std::env::set_var("FERRO_TEST_PW", "argvpass");
        let r = run_password_eval(&PasswordEval::Argv(vec![
            "printf".into(),
            "%s".into(),
            "$FERRO_TEST_PW".into(),
        ]));
        assert_eq!(r, Ok("argvpass".to_string()));
    }

    #[test]
    fn password_eval_nonzero_exit_and_empty_output_fail() {
        assert!(run_password_eval(&PasswordEval::Shell("exit 3".into())).is_err());
        assert!(run_password_eval(&PasswordEval::Shell("true".into())).is_err());
    }

    #[test]
    fn password_eval_times_out_without_waiting_for_the_child() {
        let start = std::time::Instant::now();
        let r = run_password_eval_timeout(
            &PasswordEval::Shell("sleep 5".into()),
            std::time::Duration::from_millis(200),
        );
        assert!(r.is_err(), "a hung command must time out");
        assert!(
            start.elapsed() < std::time::Duration::from_secs(3),
            "the timeout must not block on the child"
        );
    }

    #[test]
    fn password_eval_resolves_at_config_load() {
        let mut f = NamedTempFile::new().unwrap();
        write!(
            f,
            "BaseURL=\"https://x\"\nUsername=\"u\"\nPasswordEval=\"printf loadpass\"\n"
        )
        .unwrap();
        let c = Config::load_from_file(f.path()).unwrap();
        assert_eq!(c.password_str(), "loadpass");
    }

    #[test]
    fn save_preserves_password_eval_and_omits_inline_password() {
        let c = Config {
            base_url: "https://x".into(),
            password: "resolved-secret".into(),
            password_eval: Some(PasswordEval::Shell("printf x".into())),
            ..Default::default()
        };
        let f = NamedTempFile::new().unwrap();
        c.save_to_file(f.path()).unwrap();
        let written = std::fs::read_to_string(f.path()).unwrap();
        assert!(
            written.contains("PasswordEval"),
            "PasswordEval preserved:\n{written}"
        );
        assert!(
            !written.contains("resolved-secret"),
            "the resolved plaintext must not be written back inline:\n{written}"
        );
    }

    #[test]
    fn save_with_keyring_marker_omits_inline_password() {
        let c = Config {
            base_url: "https://x".into(),
            username: "u".into(),
            password: "resolved-secret".into(),
            password_keyring: true,
            ..Default::default()
        };
        let f = NamedTempFile::new().unwrap();
        c.save_to_file(f.path()).unwrap();
        let written = std::fs::read_to_string(f.path()).unwrap();
        assert!(
            written.contains("PasswordKeyring = true"),
            "keyring marker preserved:\n{written}"
        );
        assert!(
            !written.contains("resolved-secret"),
            "the resolved plaintext must not be written inline when keyring holds it:\n{written}"
        );
    }

    #[test]
    fn test_config_parse() {
        let toml_content = r#"
BaseURL = "https://example.com"
Username = "testuser"
Password = "testpass"
"#;

        let mut file = NamedTempFile::new().unwrap();
        file.write_all(toml_content.as_bytes()).unwrap();

        let config = Config::load_from_file(file.path()).unwrap();
        assert_eq!(config.base_url, "https://example.com");
        assert_eq!(config.username, "testuser");
        assert_eq!(config.password_str(), "testpass");
    }

    #[test]
    fn test_is_configured() {
        let mut config = Config::new();
        assert!(!config.is_configured());

        config.base_url = "https://example.com".to_string();
        config.username = "user".to_string();
        config.password = Secret::from_string("pass".to_string());
        assert!(config.is_configured());
    }

    #[test]
    fn defaults_match_documented_values() {
        let c = Config::default();
        assert_eq!(c.cava_size, 40);
        assert_eq!(c.cover_art_size, 16);
        assert!(c.daemon, "daemon defaults on");
        assert!(!c.cava);
        assert!(!c.cover_art);
        assert!(!c.auto_continue);
        assert_eq!(c.repeat_mode, RepeatMode::Off);
    }

    #[test]
    fn replay_gain_defaults_off_and_round_trips_through_the_file(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let d = Config::default();
        assert_eq!(d.replay_gain, ReplayGainMode::Off);
        assert_eq!(d.replay_gain_preamp, 0);

        let c = Config {
            replay_gain: ReplayGainMode::Album,
            replay_gain_preamp: -6,
            ..Default::default()
        };
        let f = NamedTempFile::new()?;
        c.save_to_file(f.path())?;
        let written = std::fs::read_to_string(f.path())?;
        assert!(written.contains("ReplayGain = \"Album\""), "{written}");
        assert!(written.contains("ReplayGainPreamp = -6"), "{written}");
        let back = Config::load_from_file(f.path())?;
        assert_eq!(back.replay_gain, ReplayGainMode::Album);
        assert_eq!(back.replay_gain_preamp, -6);
        Ok(())
    }

    #[test]
    fn replay_gain_mode_maps_to_mpv_values() {
        assert_eq!(ReplayGainMode::Off.mpv_value(), "no");
        assert_eq!(ReplayGainMode::Track.mpv_value(), "track");
        assert_eq!(ReplayGainMode::Album.mpv_value(), "album");
    }

    #[test]
    fn replay_gain_preamp_clamps_to_the_supported_range() {
        assert_eq!(clamp_replay_gain_preamp(100), 15);
        assert_eq!(clamp_replay_gain_preamp(-100), -15);
        assert_eq!(clamp_replay_gain_preamp(7), 7);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let toml = "BaseURL = \"https://x\"\n";
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(toml.as_bytes()).unwrap();
        let c = Config::load_from_file(file.path()).unwrap();
        assert_eq!(c.base_url, "https://x");
        assert_eq!(c.cava_size, 40, "CavaSize falls back");
        assert_eq!(c.cover_art_size, 16, "CoverArtSize falls back");
        assert!(c.daemon, "Daemon defaults true");
    }

    #[test]
    fn cava_view_keys_round_trip_and_clamp() -> Result<(), Box<dyn std::error::Error>> {
        let toml = "CavaBands = 64\nCavaLowFreq = 50\nCavaHighFreq = 12000\nCavaAxes = true\n";
        let mut file = NamedTempFile::new()?;
        file.write_all(toml.as_bytes())?;
        let c = Config::load_from_file(file.path())?;
        let v = c.cava_view();
        assert_eq!(
            (v.bands, v.low_hz, v.high_hz, v.axes),
            (Some(64), Some(50), Some(12000), true)
        );

        let out = NamedTempFile::new()?;
        c.save_to_file(out.path())?;
        let back = Config::load_from_file(out.path())?;
        assert_eq!(back.cava_view(), v);

        let wild = Config {
            cava_overrides: CavaView {
                bands: Some(3),
                low_hz: Some(0),
                high_hz: Some(1),
                ..CavaView::default()
            },
            ..Default::default()
        };
        let v = wild.cava_view();
        assert_eq!(
            (v.bands, v.low_hz, v.high_hz),
            (Some(8), Some(10), Some(2000))
        );
        Ok(())
    }

    #[test]
    fn defaults_saved_by_older_versions_are_not_overrides() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut old = NamedTempFile::new()?;
        old.write_all(b"CavaBands = 0\nCavaLowFreq = 10\nCavaHighFreq = 12000\n")?;
        let c = Config::load_from_file(old.path())?;
        let v = c.cava_view();
        assert_eq!((v.bands, v.low_hz, v.high_hz), (None, None, Some(12000)));

        let new = NamedTempFile::new()?;
        c.save_to_file(new.path())?;
        let written = std::fs::read_to_string(new.path())?;
        assert!(!written.contains("CavaBands"), "{written}");
        assert!(written.contains("ConfigVersion = 1"), "{written}");

        let newer = Config {
            config_version: 9,
            ..Default::default()
        };
        newer.save_to_file(new.path())?;
        assert_eq!(Config::load_from_file(new.path())?.config_version, 9);
        Ok(())
    }

    #[test]
    fn an_override_equal_to_the_default_survives_a_save() -> Result<(), Box<dyn std::error::Error>>
    {
        let c = Config {
            cava_overrides: CavaView {
                high_hz: Some(18000),
                stereo: Some(false),
                ..CavaView::default()
            },
            ..Default::default()
        };
        let f = NamedTempFile::new()?;
        c.save_to_file(f.path())?;
        assert_eq!(
            Config::load_from_file(f.path())?.cava_view(),
            c.cava_overrides
        );
        Ok(())
    }

    #[test]
    fn a_background_process_left_by_the_password_command_does_not_block() {
        let start = std::time::Instant::now();
        let eval = PasswordEval::Shell("sleep 20 & echo pw".into());
        let got = run_password_eval_timeout(&eval, std::time::Duration::from_secs(10));
        assert_eq!(got.as_deref(), Ok("pw"));
        assert!(start.elapsed() < std::time::Duration::from_secs(8));
    }

    #[test]
    fn corrupt_toml_returns_error() {
        let toml = "this is not valid = = toml [[";
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(toml.as_bytes()).unwrap();
        let r = Config::load_from_file(file.path());
        assert!(r.is_err(), "corrupt TOML should not parse");
    }

    #[test]
    fn unknown_field_is_ignored_not_fatal() {
        let toml = "BaseURL = \"x\"\nUnknownKey = 5\n";
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(toml.as_bytes()).unwrap();
        let c = Config::load_from_file(file.path()).expect("unknown fields tolerated");
        assert_eq!(c.base_url, "x");
    }

    #[test]
    fn repeat_mode_serializes_in_pascal_case() {
        for (mode, expected) in [
            (RepeatMode::Off, "\"Off\""),
            (RepeatMode::One, "\"One\""),
            (RepeatMode::All, "\"All\""),
        ] {
            let s = toml::Value::try_from(mode).unwrap();
            assert_eq!(s.to_string(), expected, "{mode:?} serializes as {expected}");
        }
    }

    #[test]
    fn cover_art_size_round_trip_preserved() {
        let toml = "BaseURL = \"x\"\nCoverArtSize = 22\n";
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(toml.as_bytes()).unwrap();
        let c = Config::load_from_file(file.path()).unwrap();
        assert_eq!(c.cover_art_size, 22);
    }

    #[test]
    fn repeat_mode_explicit_value_loads() {
        let toml = "BaseURL = \"x\"\nRepeatMode = \"All\"\n";
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(toml.as_bytes()).unwrap();
        let c = Config::load_from_file(file.path()).unwrap();
        assert_eq!(c.repeat_mode, RepeatMode::All);
    }

    #[test]
    fn cycle_visits_all_three_modes() {
        assert_eq!(RepeatMode::Off.cycle(), RepeatMode::One);
        assert_eq!(RepeatMode::One.cycle(), RepeatMode::All);
        assert_eq!(RepeatMode::All.cycle(), RepeatMode::Off);
    }

    #[test]
    fn labels_are_lowercase_words() {
        assert_eq!(RepeatMode::Off.label(), "off");
        assert_eq!(RepeatMode::One.label(), "one");
        assert_eq!(RepeatMode::All.label(), "all");
    }

    #[test]
    fn next_manual_off_advances_then_stops_at_end() {
        let mode = RepeatMode::Off;
        assert_eq!(mode.next_manual(0, 3), Some(1));
        assert_eq!(mode.next_manual(1, 3), Some(2));
        assert_eq!(
            mode.next_manual(2, 3),
            None,
            "Off does not wrap on manual Next"
        );
    }

    #[test]
    fn next_manual_all_wraps_at_end() {
        let mode = RepeatMode::All;
        assert_eq!(mode.next_manual(0, 3), Some(1));
        assert_eq!(mode.next_manual(2, 3), Some(0), "All wraps at end");
    }

    #[test]
    fn next_manual_one_still_advances_on_manual_skip() {
        let mode = RepeatMode::One;
        assert_eq!(
            mode.next_manual(0, 3),
            Some(1),
            "manual Next under repeat-One should still move forward"
        );
        assert_eq!(
            mode.next_manual(2, 3),
            Some(0),
            "repeat-One wraps on manual Next"
        );
    }

    #[test]
    fn next_auto_off_advances_then_stops_at_end() {
        let mode = RepeatMode::Off;
        assert_eq!(mode.next_auto(0, 3), Some(1));
        assert_eq!(mode.next_auto(1, 3), Some(2));
        assert_eq!(
            mode.next_auto(2, 3),
            None,
            "Off returns None at end so the caller can trigger auto-continue or stop"
        );
    }

    #[test]
    fn next_auto_all_wraps_at_end() {
        let mode = RepeatMode::All;
        assert_eq!(mode.next_auto(2, 3), Some(0), "All wraps on auto-advance");
    }

    #[test]
    fn next_auto_one_repeats_current_track() {
        let mode = RepeatMode::One;
        assert_eq!(
            mode.next_auto(0, 3),
            Some(0),
            "repeat-One repeats the same index on auto-advance"
        );
        assert_eq!(mode.next_auto(2, 3), Some(2));
    }

    #[test]
    fn next_handlers_return_none_on_empty_queue() {
        for mode in [RepeatMode::Off, RepeatMode::One, RepeatMode::All] {
            assert_eq!(
                mode.next_manual(0, 0),
                None,
                "{mode:?} manual on empty queue"
            );
            assert_eq!(mode.next_auto(0, 0), None, "{mode:?} auto on empty queue");
        }
    }

    #[test]
    fn prev_wrap_off_returns_none_at_start() {
        assert_eq!(
            RepeatMode::Off.prev_wrap(3),
            None,
            "Off does not wrap on Previous from position 0"
        );
    }

    #[test]
    fn prev_wrap_all_and_one_wrap_to_last_track() {
        assert_eq!(RepeatMode::All.prev_wrap(3), Some(2));
        assert_eq!(RepeatMode::One.prev_wrap(3), Some(2));
    }

    #[test]
    fn prev_wrap_empty_queue_returns_none() {
        for mode in [RepeatMode::Off, RepeatMode::One, RepeatMode::All] {
            assert_eq!(mode.prev_wrap(0), None);
        }
    }
}
