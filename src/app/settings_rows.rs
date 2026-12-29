//! Rows of the Settings page: collapsible sections and the fields inside them.

use crate::cava_view::CavaOption;

/// A collapsible group of settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    /// Theme.
    Display,
    /// Everything cava.
    Visualizer,
    /// Cover art.
    NowPlaying,
    /// Repeat, scrobbling, gain and queue rules.
    Playback,
    /// Daemon and notifications.
    System,
}

/// One adjustable setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsField {
    /// Color theme.
    Theme,
    /// Visualiser on/off.
    Cava,
    /// Visualiser height.
    CavaSize,
    /// Axes around the visualiser.
    CavaAxes,
    /// Source of the visualiser colours.
    CavaColors,
    /// An option that cava's own config also has.
    CavaOption(CavaOption),
    /// Cover art on/off.
    CoverArt,
    /// Now-playing height with cover art.
    CoverArtSize,
    /// Repeat mode.
    Repeat,
    /// Random songs when the queue ends.
    AutoContinue,
    /// Report plays to the server.
    Scrobble,
    /// Replay gain mode.
    ReplayGain,
    /// Replay gain preamp.
    ReplayGainPreamp,
    /// Queue filter rules on/off.
    QueueFilter,
    /// Background daemon on/off.
    Daemon,
    /// Desktop notifications on/off.
    Notifications,
}

/// A selectable line of the Settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsRow {
    /// A section heading; opens and closes its fields.
    Section(SettingsSection),
    /// A setting inside an open section.
    Field(SettingsField),
}

impl From<SettingsField> for SettingsRow {
    fn from(f: SettingsField) -> Self {
        Self::Field(f)
    }
}

impl SettingsSection {
    /// Every section, top to bottom.
    pub const ALL: [Self; 5] = [
        Self::Display,
        Self::Visualizer,
        Self::NowPlaying,
        Self::Playback,
        Self::System,
    ];

    /// Heading text.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Display => "Display",
            Self::Visualizer => "Visualizer",
            Self::NowPlaying => "Now Playing",
            Self::Playback => "Playback",
            Self::System => "System",
        }
    }

    /// The fields in this section, top to bottom.
    #[must_use]
    pub fn fields(self) -> Vec<SettingsField> {
        use SettingsField as F;
        match self {
            Self::Display => vec![F::Theme],
            Self::Visualizer => [F::Cava, F::CavaSize, F::CavaAxes, F::CavaColors]
                .into_iter()
                .chain(CavaOption::ALL.map(F::CavaOption))
                .collect(),
            Self::NowPlaying => vec![F::CoverArt, F::CoverArtSize],
            Self::Playback => vec![
                F::Repeat,
                F::AutoContinue,
                F::Scrobble,
                F::ReplayGain,
                F::ReplayGainPreamp,
                F::QueueFilter,
            ],
            Self::System => vec![F::Daemon, F::Notifications],
        }
    }
}

impl SettingsField {
    /// Row label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Cava => "Cava Visualizer",
            Self::CavaSize => "Cava Size",
            Self::CavaAxes => "Cava Axes",
            Self::CavaColors => "Cava Colors",
            Self::CavaOption(opt) => match opt {
                CavaOption::Bands => "Cava Bands",
                CavaOption::LowFreq => "Cava Low Freq",
                CavaOption::HighFreq => "Cava High Freq",
                CavaOption::BarWidth => "Cava Bar Width",
                CavaOption::BarSpacing => "Cava Bar Spacing",
                CavaOption::Orientation => "Cava Orientation",
                CavaOption::Stereo => "Cava Stereo",
                CavaOption::Reverse => "Cava Reverse",
                CavaOption::Framerate => "Cava Framerate",
                CavaOption::Autosens => "Cava Auto Sens",
                CavaOption::Sensitivity => "Cava Sensitivity",
                CavaOption::NoiseReduction => "Cava Noise Reduce",
                CavaOption::Monstercat => "Cava Monstercat",
                CavaOption::Waves => "Cava Waves",
            },
            Self::CoverArt => "Cover Art",
            Self::CoverArtSize => "Cover Art Size",
            Self::Repeat => "Repeat",
            Self::AutoContinue => "Auto-continue",
            Self::Scrobble => "Scrobble",
            Self::ReplayGain => "ReplayGain",
            Self::ReplayGainPreamp => "ReplayGain Preamp",
            Self::QueueFilter => "Queue Filter",
            Self::Daemon => "Daemon",
            Self::Notifications => "Notifications",
        }
    }

    /// True for a setting that does nothing without the cava program.
    #[must_use]
    pub const fn needs_cava(self) -> bool {
        matches!(
            self,
            Self::Cava | Self::CavaSize | Self::CavaAxes | Self::CavaColors | Self::CavaOption(_)
        )
    }
}
