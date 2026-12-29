//! Visualiser options, how they combine with the user's cava config, and the geometry they imply.

use serde::{Deserialize, Serialize};

use crate::cava_user::{leading_number, CavaUserConfig};
use crate::num::u16_sat;

/// Fewest bands a fixed band count may use.
pub const MIN_BANDS: u16 = 8;
/// Most bands a fixed band count may use.
pub const MAX_BANDS: u16 = 256;
/// Columns the level axis takes on the left of the bars.
pub const LEVEL_GUTTER: u16 = 5;

// cava refuses more bars than this per channel.
const MAX_BARS_PER_CHANNEL: u16 = 512;
const LOW_FREQS: [u32; 10] = [10, 20, 30, 50, 80, 100, 150, 200, 300, 500];
const HIGH_FREQS: [u32; 12] = [
    2000, 4000, 6000, 8000, 10000, 12000, 14000, 16000, 18000, 20000, 22000, 24000,
];
const FRAMERATES: [u32; 9] = [15, 24, 30, 45, 60, 75, 90, 120, 144];
const SENSITIVITIES: [u32; 11] = [10, 25, 50, 75, 100, 125, 150, 200, 300, 400, 500];
const FREQ_TICKS: [(u32, &str); 10] = [
    (20, "20Hz"),
    (50, "50Hz"),
    (100, "100Hz"),
    (200, "200Hz"),
    (500, "500Hz"),
    (1000, "1kHz"),
    (2000, "2kHz"),
    (5000, "5kHz"),
    (10000, "10kHz"),
    (20000, "20kHz"),
];

/// A visualiser option that also exists in cava's own config.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CavaOption {
    /// Band count; 0 fills the width.
    Bands,
    /// Lowest frequency in Hz.
    LowFreq,
    /// Highest frequency in Hz.
    HighFreq,
    /// Columns per bar; 0 sizes the bars to the width.
    BarWidth,
    /// Empty columns between bars.
    BarSpacing,
    /// Side the bars grow from.
    Orientation,
    /// Separate left and right channels.
    Stereo,
    /// Reverse the frequency order.
    Reverse,
    /// Frames per second.
    Framerate,
    /// Let cava adjust the sensitivity by itself.
    Autosens,
    /// Sensitivity in percent.
    Sensitivity,
    /// Noise reduction, 0 (fast) to 100 (smooth).
    NoiseReduction,
    /// Smooth neighbouring bars into peaks.
    Monstercat,
    /// Smooth neighbouring bars into waves.
    Waves,
}

impl CavaOption {
    /// Every option, in Settings order.
    pub const ALL: [Self; 14] = [
        Self::Bands,
        Self::LowFreq,
        Self::HighFreq,
        Self::BarWidth,
        Self::BarSpacing,
        Self::Orientation,
        Self::Stereo,
        Self::Reverse,
        Self::Framerate,
        Self::Autosens,
        Self::Sensitivity,
        Self::NoiseReduction,
        Self::Monstercat,
        Self::Waves,
    ];

    /// The `section:key` this option has in cava's config.
    #[must_use]
    pub const fn ini_key(self) -> &'static str {
        match self {
            Self::Bands => "general:bars",
            Self::LowFreq => "general:lower_cutoff_freq",
            Self::HighFreq => "general:higher_cutoff_freq",
            Self::BarWidth => "general:bar_width",
            Self::BarSpacing => "general:bar_spacing",
            Self::Orientation => "output:orientation",
            Self::Stereo => "output:channels",
            Self::Reverse => "output:reverse",
            Self::Framerate => "general:framerate",
            Self::Autosens => "general:autosens",
            Self::Sensitivity => "general:sensitivity",
            Self::NoiseReduction => "smoothing:noise_reduction",
            Self::Monstercat => "smoothing:monstercat",
            Self::Waves => "smoothing:waves",
        }
    }

    /// The value used when neither ferrosonic nor the cava config sets one.
    #[must_use]
    pub const fn default_value(self) -> u32 {
        match self {
            Self::Bands
            | Self::BarWidth
            | Self::BarSpacing
            | Self::Stereo
            | Self::Reverse
            | Self::Monstercat
            | Self::Waves => 0,
            Self::Orientation => Orientation::Horizontal as u32,
            Self::Autosens => 1,
            Self::LowFreq => 10,
            Self::HighFreq => 18000,
            Self::Framerate => 60,
            Self::Sensitivity => 100,
            Self::NoiseReduction => 11,
        }
    }

    fn ladder(self) -> Vec<u32> {
        match self {
            Self::Bands => std::iter::once(0)
                .chain((u32::from(MIN_BANDS)..=u32::from(MAX_BANDS)).step_by(8))
                .collect(),
            Self::LowFreq => LOW_FREQS.to_vec(),
            Self::HighFreq => HIGH_FREQS.to_vec(),
            Self::BarWidth => (0..=8).collect(),
            Self::BarSpacing => (0..=4).collect(),
            Self::Orientation => (0..=5).collect(),
            Self::Stereo | Self::Reverse | Self::Autosens | Self::Monstercat | Self::Waves => {
                vec![0, 1]
            }
            Self::Framerate => FRAMERATES.to_vec(),
            Self::Sensitivity => SENSITIVITIES.to_vec(),
            Self::NoiseReduction => (0..=100).step_by(5).collect(),
        }
    }

    /// True for a switch or a side: its values have no lowest and highest.
    const fn is_choice(self) -> bool {
        matches!(
            self,
            Self::Orientation
                | Self::Stereo
                | Self::Reverse
                | Self::Autosens
                | Self::Monstercat
                | Self::Waves
        )
    }

    /// Pull a value into the range the option supports.
    fn clamp(self, v: u32) -> u32 {
        if v == 0 && self == Self::Bands {
            return 0;
        }
        let ladder = self.ladder();
        let first = if self == Self::Bands {
            u32::from(MIN_BANDS)
        } else {
            ladder[0]
        };
        v.clamp(first, ladder[ladder.len() - 1])
    }

    /// Read this option from the text cava's config gives it.
    fn parse(self, raw: &str) -> Option<u32> {
        match self {
            Self::Orientation => Orientation::ALL
                .iter()
                .find(|o| o.ini_value() == raw)
                .map(|&o| o as u32),
            Self::Stereo => match raw {
                "stereo" => Some(1),
                "mono" => Some(0),
                _ => None,
            },
            // cava reads monstercat as a strength, so 1.5 also means on.
            Self::Monstercat => raw.parse::<f64>().ok().map(|v| u32::from(v > 0.0)),
            _ => leading_number(raw),
        }
    }

    /// The value as shown in Settings.
    #[must_use]
    pub fn text(self, v: u32) -> String {
        match self {
            Self::Bands | Self::BarWidth if v == 0 => "Auto".to_string(),
            Self::LowFreq | Self::HighFreq => format!("{v} Hz"),
            Self::Framerate => format!("{v} fps"),
            Self::Sensitivity | Self::NoiseReduction => format!("{v}%"),
            Self::Orientation => Orientation::from_index(v).label().to_string(),
            Self::Stereo | Self::Reverse | Self::Autosens | Self::Monstercat | Self::Waves => {
                if v == 0 { "Off" } else { "On" }.to_string()
            }
            Self::Bands | Self::BarWidth | Self::BarSpacing => v.to_string(),
        }
    }
}

/// Side of the visualiser the bars grow from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Orientation {
    /// Up from the bottom.
    Bottom,
    /// Down from the top.
    Top,
    /// Right from the left edge.
    Left,
    /// Left from the right edge.
    Right,
    /// Up and down from a horizontal centre line.
    Horizontal,
    /// Left and right from a vertical centre line.
    Vertical,
}

impl Orientation {
    const ALL: [Self; 6] = [
        Self::Bottom,
        Self::Top,
        Self::Left,
        Self::Right,
        Self::Horizontal,
        Self::Vertical,
    ];

    fn from_index(i: u32) -> Self {
        usize::try_from(i)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or(Self::Horizontal)
    }

    /// The word cava's config uses.
    #[must_use]
    pub const fn ini_value(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Top => "top",
            Self::Left => "left",
            Self::Right => "right",
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Bottom => "Bottom",
            Self::Top => "Top",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Horizontal => "Split horizontal",
            Self::Vertical => "Split vertical",
        }
    }

    /// Bars lie on their side, so they stack over the rows instead of the columns.
    const fn sideways(self) -> bool {
        matches!(self, Self::Left | Self::Right | Self::Vertical)
    }
}

/// Where the visualiser colours come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CavaColors {
    /// The cava config if it sets colours, else the ferrosonic theme.
    #[default]
    Auto,
    /// Always the ferrosonic theme.
    Theme,
    /// Always the cava config.
    Cava,
}

impl CavaColors {
    /// Step through `Auto -> Theme -> Cava -> Auto`, backwards when `dir` is negative.
    #[must_use]
    pub const fn cycle(self, dir: i32) -> Self {
        match (self, dir < 0) {
            (Self::Auto, false) | (Self::Cava, true) => Self::Theme,
            (Self::Theme, false) | (Self::Auto, true) => Self::Cava,
            (Self::Cava, false) | (Self::Theme, true) => Self::Auto,
        }
    }
}

/// Visualiser settings. `None` means "not changed in ferrosonic": the user's
/// cava config decides, then the ferrosonic default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CavaView {
    /// Band count; 0 fills the width, otherwise 8..=256.
    #[serde(rename = "CavaBands", default, skip_serializing_if = "Option::is_none")]
    pub bands: Option<u16>,
    /// Lowest frequency shown, in Hz (10..=500).
    #[serde(
        rename = "CavaLowFreq",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub low_hz: Option<u32>,
    /// Highest frequency shown, in Hz (2000..=24000).
    #[serde(
        rename = "CavaHighFreq",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub high_hz: Option<u32>,
    /// Draw a frequency axis under the bars and a level axis on the left.
    #[serde(rename = "CavaAxes", default)]
    pub axes: bool,
    /// Where the colours come from.
    #[serde(rename = "CavaColors", default)]
    pub colors: CavaColors,
    /// Columns per bar (0..=8); 0 sizes the bars to the width.
    #[serde(
        rename = "CavaBarWidth",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub bar_width: Option<u16>,
    /// Empty columns between bars (0..=4).
    #[serde(
        rename = "CavaBarSpacing",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub bar_spacing: Option<u16>,
    /// Side the bars grow from.
    #[serde(
        rename = "CavaOrientation",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub orientation: Option<Orientation>,
    /// Separate left and right channels.
    #[serde(
        rename = "CavaStereo",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub stereo: Option<bool>,
    /// Reverse the frequency order.
    #[serde(
        rename = "CavaReverse",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub reverse: Option<bool>,
    /// Frames per second (15..=144).
    #[serde(
        rename = "CavaFramerate",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub framerate: Option<u16>,
    /// Let cava adjust the sensitivity by itself.
    #[serde(
        rename = "CavaAutosens",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub autosens: Option<bool>,
    /// Sensitivity in percent (10..=500).
    #[serde(
        rename = "CavaSensitivity",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub sensitivity: Option<u16>,
    /// Noise reduction (0..=100).
    #[serde(
        rename = "CavaNoiseReduction",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub noise_reduction: Option<u16>,
    /// Smooth neighbouring bars into peaks.
    #[serde(
        rename = "CavaMonstercat",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub monstercat: Option<bool>,
    /// Smooth neighbouring bars into waves.
    #[serde(rename = "CavaWaves", default, skip_serializing_if = "Option::is_none")]
    pub waves: Option<bool>,
}

impl CavaView {
    /// The override for `opt`, or `None` while the cava config decides.
    #[must_use]
    pub fn get(&self, opt: CavaOption) -> Option<u32> {
        match opt {
            CavaOption::Bands => self.bands.map(u32::from),
            CavaOption::LowFreq => self.low_hz,
            CavaOption::HighFreq => self.high_hz,
            CavaOption::BarWidth => self.bar_width.map(u32::from),
            CavaOption::BarSpacing => self.bar_spacing.map(u32::from),
            CavaOption::Orientation => self.orientation.map(|o| o as u32),
            CavaOption::Stereo => self.stereo.map(u32::from),
            CavaOption::Reverse => self.reverse.map(u32::from),
            CavaOption::Framerate => self.framerate.map(u32::from),
            CavaOption::Autosens => self.autosens.map(u32::from),
            CavaOption::Sensitivity => self.sensitivity.map(u32::from),
            CavaOption::NoiseReduction => self.noise_reduction.map(u32::from),
            CavaOption::Monstercat => self.monstercat.map(u32::from),
            CavaOption::Waves => self.waves.map(u32::from),
        }
    }

    /// Set or clear the override for `opt`, clamped to the supported range.
    pub fn set(&mut self, opt: CavaOption, value: Option<u32>) {
        let value = value.map(|v| opt.clamp(v));
        let short = value.map(|v| u16::try_from(v).unwrap_or(u16::MAX));
        let on = value.map(|v| v != 0);
        match opt {
            CavaOption::Bands => self.bands = short,
            CavaOption::LowFreq => self.low_hz = value,
            CavaOption::HighFreq => self.high_hz = value,
            CavaOption::BarWidth => self.bar_width = short,
            CavaOption::BarSpacing => self.bar_spacing = short,
            CavaOption::Orientation => self.orientation = value.map(Orientation::from_index),
            CavaOption::Stereo => self.stereo = on,
            CavaOption::Reverse => self.reverse = on,
            CavaOption::Framerate => self.framerate = short,
            CavaOption::Autosens => self.autosens = on,
            CavaOption::Sensitivity => self.sensitivity = short,
            CavaOption::NoiseReduction => self.noise_reduction = short,
            CavaOption::Monstercat => self.monstercat = on,
            CavaOption::Waves => self.waves = on,
        }
    }

    /// Pull hand-edited values into the supported ranges.
    ///
    /// ```
    /// use ferrosonic::cava_view::CavaView;
    /// let v = CavaView { bands: Some(3), high_hz: Some(99999), ..CavaView::default() }.clamped();
    /// assert_eq!((v.bands, v.low_hz, v.high_hz), (Some(8), None, Some(24000)));
    /// ```
    #[must_use]
    pub fn clamped(mut self) -> Self {
        for opt in CavaOption::ALL {
            self.set(opt, self.get(opt));
        }
        self
    }

    /// Step `opt` in `dir` from the value on screen. A number stops at the end
    /// of its range; a switch or a side starts over.
    pub fn step(&mut self, opt: CavaOption, shown: u32, dir: i32) {
        let from = self.get(opt).unwrap_or(shown);
        let mut ladder = opt.ladder();
        if dir < 0 {
            ladder.reverse();
        }
        let next = ladder
            .iter()
            .find(|&&v| if dir > 0 { v > from } else { v < from });
        let next = next.or_else(|| ladder.first().filter(|_| opt.is_choice()));
        if let Some(&v) = next {
            self.set(opt, Some(v));
        }
    }

    /// Settle every option: override, then the user's cava config, then the default.
    #[must_use]
    pub fn resolve(&self, user: &CavaUserConfig) -> CavaPlan {
        let mut plan = CavaPlan {
            values: CavaOption::ALL.map(|opt| {
                self.get(opt)
                    .map(|v| opt.clamp(v))
                    .or_else(|| user.get(opt.ini_key()).and_then(|raw| opt.parse(raw)))
                    .unwrap_or_else(|| opt.default_value())
            }),
            axes: self.axes,
        };
        // cava's own channel default is stereo, so split_stereo alone implies it.
        if self.stereo.is_none()
            && user.get(CavaOption::Stereo.ini_key()).is_none()
            && user.get("output:split_stereo") == Some("1")
        {
            plan.put(CavaOption::Stereo, 1);
        }
        // The axis labels only describe mono bars that rise from the bottom.
        if self.axes {
            plan.put(CavaOption::Orientation, Orientation::Bottom as u32);
            plan.put(CavaOption::Stereo, 0);
            plan.put(CavaOption::Reverse, 0);
        }
        // cava exits when the range is inverted or passes half the sample rate.
        let high = plan
            .get(CavaOption::HighFreq)
            .min(user.sample_rate() / 2)
            .max(20);
        plan.put(CavaOption::HighFreq, high);
        if plan.get(CavaOption::LowFreq) >= high {
            plan.put(CavaOption::LowFreq, 10);
        }
        plan
    }

    /// Columns left for the bars once the level axis takes its gutter.
    #[must_use]
    pub const fn plot_width(&self, total: u16) -> u16 {
        if self.axes {
            total.saturating_sub(LEVEL_GUTTER)
        } else {
            total
        }
    }
}

/// Final value of every option, as handed to cava.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CavaPlan {
    values: [u32; CavaOption::ALL.len()],
    /// Whether the axes are drawn.
    pub axes: bool,
}

impl CavaPlan {
    /// The settled value of `opt`.
    #[must_use]
    pub const fn get(&self, opt: CavaOption) -> u32 {
        self.values[opt as usize]
    }

    const fn put(&mut self, opt: CavaOption, value: u32) {
        self.values[opt as usize] = value;
    }

    /// The settled bar direction.
    #[must_use]
    pub fn orientation(&self) -> Orientation {
        Orientation::from_index(self.get(CavaOption::Orientation))
    }

    /// Fit the bars into a `plot_w` by `rows` area.
    #[must_use]
    pub fn layout(&self, plot_w: u16, rows: u16) -> BandLayout {
        let sideways = self.orientation().sideways();
        let short = |opt| u16::try_from(self.get(opt)).unwrap_or(u16::MAX);
        let mut layout = fit_bars(
            if sideways { rows } else { plot_w },
            short(CavaOption::Bands),
            short(CavaOption::BarWidth),
            short(CavaOption::BarSpacing),
            self.get(CavaOption::Stereo) != 0,
        );
        if sideways {
            layout.cols = plot_w;
        }
        layout
    }
}

/// Bands, bar width and total columns cava draws for a given plot width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandLayout {
    /// Bands drawn.
    pub bands: u16,
    /// Columns per band.
    pub bar_width: u16,
    /// Empty columns between bands.
    pub bar_spacing: u16,
    /// Columns the picture covers.
    pub cols: u16,
}

/// Fit `bands` (0 = as many as fit) into `len` cells. `width` 0 widens the bars to use the space.
fn fit_bars(len: u16, bands: u16, width: u16, spacing: u16, stereo: bool) -> BandLayout {
    if len == 0 {
        return BandLayout {
            bands: 0,
            bar_width: 1,
            bar_spacing: 0,
            cols: 0,
        };
    }
    let spacing = spacing.min(len - 1);
    let min_width = width.clamp(1, len);
    let room = u32::from(len) + u32::from(spacing);
    let most = u16_sat((room / (u32::from(min_width) + u32::from(spacing))) as usize).max(1);
    let mut n = if bands == 0 { most } else { bands.min(most) };
    n = n.min(MAX_BARS_PER_CHANNEL * if stereo { 2 } else { 1 });
    // cava needs one bar per channel and side.
    if stereo && n > 1 {
        n -= n % 2;
    }
    let bar_width = if width == 0 && bands != 0 {
        u16_sat((room / u32::from(n)) as usize) - spacing
    } else {
        min_width
    };
    BandLayout {
        bands: n,
        bar_width,
        bar_spacing: spacing,
        cols: n * bar_width + (n - 1) * spacing,
    }
}

/// Fit `bands` (0 = one per column) into `plot_w` columns with whole-column bars.
///
/// ```
/// use ferrosonic::cava_view::band_layout;
/// let l = band_layout(80, 32);
/// assert_eq!((l.bands, l.bar_width, l.cols), (32, 2, 64));
/// ```
#[must_use]
pub fn band_layout(plot_w: u16, bands: u16) -> BandLayout {
    fit_bars(plot_w, bands, 0, 0, false)
}

/// Frequency labels as `(start column, text)`, columns relative to the first bar.
///
/// Cava spaces band edges evenly on a log scale from `low` to `high`:
/// edge n sits at `low * (high / low)^(n / bands)`. A label is centred on
/// the band holding its frequency; a label that would touch the previous one is dropped.
///
/// ```
/// use ferrosonic::cava_view::{band_layout, freq_ticks};
/// let ticks = freq_ticks(band_layout(60, 0), 20, 20000);
/// assert_eq!(ticks[0], (0, "20Hz"));
/// ```
#[must_use]
pub fn freq_ticks(layout: BandLayout, low: u32, high: u32) -> Vec<(u16, &'static str)> {
    if layout.bands == 0 || low == 0 || low >= high {
        return Vec::new();
    }
    let lo = f64::from(low);
    let ratio = f64::from(high) / lo;
    let bands = f64::from(layout.bands);
    let edge = |n: u16| lo * ratio.powf(f64::from(n) / bands);
    let mut out = Vec::new();
    let mut next_free = 0u16;
    for (freq, label) in FREQ_TICKS {
        if freq < low || freq > high {
            continue;
        }
        let hz = f64::from(freq);
        let band = u16_sat(
            (0..layout.bands)
                .filter(|&n| edge(n) <= hz)
                .count()
                .saturating_sub(1),
        );
        let centre = band * (layout.bar_width + layout.bar_spacing) + layout.bar_width / 2;
        let len = u16_sat(label.len());
        let start = centre
            .saturating_sub(len / 2)
            .min(layout.cols.saturating_sub(len));
        if start < next_free {
            continue;
        }
        out.push((start, label));
        next_free = start + len + 1;
    }
    out
}

/// Level labels as `(row, text)` for `rows` bar rows. Cava reports a normalised
/// height, so these are relative percentages of the tallest bar, not dB.
///
/// ```
/// use ferrosonic::cava_view::level_ticks;
/// assert_eq!(level_ticks(10), vec![(0, "100%"), (5, "50%"), (9, "0%")]);
/// ```
#[must_use]
pub fn level_ticks(rows: u16) -> Vec<(u16, &'static str)> {
    match rows {
        0 => Vec::new(),
        1 => vec![(0, "100%")],
        2..=4 => vec![(0, "100%"), (rows - 1, "0%")],
        _ => vec![(0, "100%"), (rows / 2, "50%"), (rows - 1, "0%")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_fills_width_in_auto() {
        assert_eq!(
            band_layout(80, 0),
            BandLayout {
                bands: 80,
                bar_width: 1,
                bar_spacing: 0,
                cols: 80
            }
        );
    }

    #[test]
    fn layout_widens_bars_to_use_the_width() {
        assert_eq!(
            band_layout(100, 30),
            BandLayout {
                bands: 30,
                bar_width: 3,
                bar_spacing: 0,
                cols: 90
            }
        );
    }

    #[test]
    fn layout_caps_bands_at_one_per_column() {
        let l = band_layout(80, 256);
        assert_eq!((l.bands, l.bar_width, l.cols), (80, 1, 80));
    }

    #[test]
    fn layout_of_zero_width_is_empty() {
        assert_eq!(band_layout(0, 0).cols, 0);
        assert_eq!(band_layout(0, 64).bands, 0);
    }

    #[test]
    fn clamped_pulls_overrides_into_range_and_keeps_unset_ones() {
        let v = CavaView {
            bands: Some(900),
            low_hz: Some(1),
            sensitivity: Some(0),
            axes: true,
            ..CavaView::default()
        }
        .clamped();
        assert_eq!(
            (v.bands, v.low_hz, v.high_hz, v.sensitivity, v.axes),
            (Some(256), Some(10), None, Some(10), true)
        );
    }

    #[test]
    fn a_number_stops_at_both_ends_and_a_choice_starts_over() {
        for opt in CavaOption::ALL {
            let ladder = opt.ladder();
            let (first, last) = (ladder[0], ladder[ladder.len() - 1]);
            for (dir, end, start) in [(1, last, first), (-1, first, last)] {
                let mut v = CavaView::default();
                v.set(opt, Some(end));
                v.step(opt, end, dir);
                let want = if opt.is_choice() { start } else { end };
                assert_eq!(v.get(opt), Some(want), "{opt:?} {dir}");
            }
        }
    }

    #[test]
    fn every_value_can_be_reached_from_the_default() {
        for opt in CavaOption::ALL {
            let mut seen = std::collections::BTreeSet::new();
            let mut v = CavaView::default();
            for dir in [1, -1] {
                for _ in 0..200 {
                    v.step(opt, opt.default_value(), dir);
                    seen.extend(v.get(opt));
                }
            }
            assert_eq!(
                seen.into_iter().collect::<Vec<_>>(),
                opt.ladder(),
                "{opt:?}"
            );
        }
    }

    #[test]
    fn a_step_at_the_end_without_an_override_adds_none() {
        let mut v = CavaView::default();
        v.step(CavaOption::LowFreq, 10, -1);
        assert_eq!(v, CavaView::default());
    }

    #[test]
    fn every_default_is_the_value_of_an_empty_cava_config() {
        let plan = CavaView::default().resolve(&CavaUserConfig::default());
        for opt in CavaOption::ALL {
            assert_eq!(plan.get(opt), opt.default_value(), "{opt:?}");
        }
    }

    #[test]
    fn freq_ticks_follow_spaced_bars() {
        let user = CavaUserConfig::parse("[general]\nbar_width = 2\nbar_spacing = 1\n");
        let layout = CavaView::default().resolve(&user).layout(80, 20);
        assert_eq!((layout.bands, layout.cols), (27, 80));
        let ticks = freq_ticks(layout, 10, 18000);
        let last = ticks.last().map(|t| t.0);
        assert!(
            last > Some(60),
            "10 kHz sits near the right edge: {ticks:?}"
        );
    }

    #[test]
    fn plot_width_reserves_the_gutter_only_with_axes() {
        let v = CavaView::default();
        assert_eq!(v.plot_width(80), 80);
        assert_eq!(
            CavaView { axes: true, ..v }.plot_width(80),
            80 - LEVEL_GUTTER
        );
        assert_eq!(CavaView { axes: true, ..v }.plot_width(3), 0);
    }

    #[test]
    fn freq_ticks_sit_on_the_log_scale() {
        let ticks = freq_ticks(band_layout(60, 0), 20, 20000);
        assert_eq!(ticks[0], (0, "20Hz"));
        assert!(ticks.contains(&(11, "100Hz")), "got {ticks:?}");
    }

    #[test]
    fn freq_ticks_stay_inside_and_apart() {
        for (cols, bands) in [(40u16, 0u16), (80, 0), (120, 24), (200, 64), (24, 8)] {
            let layout = band_layout(cols, bands);
            let ticks = freq_ticks(layout, 10, 18000);
            let mut end = 0u16;
            for (i, (x, label)) in ticks.iter().enumerate() {
                let len = u16_sat(label.len());
                assert!(
                    *x + len <= layout.cols,
                    "{label} overruns at {cols}/{bands}"
                );
                assert!(i == 0 || *x > end, "{label} touches the last label");
                end = *x + len;
            }
        }
    }

    #[test]
    fn freq_ticks_only_cover_the_chosen_range() {
        let ticks = freq_ticks(band_layout(80, 0), 200, 5000);
        let labels: Vec<&str> = ticks.iter().map(|t| t.1).collect();
        assert_eq!(labels, ["200Hz", "500Hz", "1kHz", "2kHz", "5kHz"]);
    }

    #[test]
    fn freq_ticks_wider_bars_centre_on_their_band() {
        let layout = band_layout(80, 16);
        assert_eq!(layout.bar_width, 5);
        let ticks = freq_ticks(layout, 10, 18000);
        for (x, label) in ticks {
            let centre = x + u16_sat(label.len()) / 2;
            assert!(centre < layout.cols);
        }
    }

    #[test]
    fn freq_ticks_empty_without_a_range_or_bands() {
        assert_eq!(freq_ticks(band_layout(0, 0), 10, 18000), Vec::new());
        assert_eq!(freq_ticks(band_layout(80, 0), 500, 500), Vec::new());
    }

    #[test]
    fn level_ticks_scale_with_height() {
        assert_eq!(level_ticks(0), Vec::new());
        assert_eq!(level_ticks(1), vec![(0, "100%")]);
        assert_eq!(level_ticks(3), vec![(0, "100%"), (2, "0%")]);
        assert_eq!(level_ticks(10), vec![(0, "100%"), (5, "50%"), (9, "0%")]);
    }
}
