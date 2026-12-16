//! Visualiser band count, frequency range and axes, plus the geometry they imply.

use serde::{Deserialize, Serialize};

use crate::num::u16_sat;

/// Fewest bands a fixed band count may use.
pub const MIN_BANDS: u16 = 8;
/// Most bands a fixed band count may use.
pub const MAX_BANDS: u16 = 256;
/// Columns the level axis takes on the left of the bars.
pub const LEVEL_GUTTER: u16 = 5;

const BANDS_STEP: u16 = 8;
const LOW_FREQS: [u32; 10] = [10, 20, 30, 50, 80, 100, 150, 200, 300, 500];
const HIGH_FREQS: [u32; 12] = [
    2000, 4000, 6000, 8000, 10000, 12000, 14000, 16000, 18000, 20000, 22000, 24000,
];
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

/// How the visualiser splits the spectrum and whether it draws axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CavaView {
    /// Band count; 0 fills the width, one band per column.
    pub bands: u16,
    /// Lowest frequency shown, in Hz.
    pub low_hz: u32,
    /// Highest frequency shown, in Hz.
    pub high_hz: u32,
    /// Draw a frequency axis under the bars and a level axis on the left.
    pub axes: bool,
}

impl Default for CavaView {
    fn default() -> Self {
        Self {
            bands: 0,
            low_hz: 10,
            high_hz: 18000,
            axes: false,
        }
    }
}

fn step_ladder(cur: u32, ladder: &[u32], dir: i32) -> u32 {
    let next = if dir > 0 {
        ladder.iter().copied().find(|&v| v > cur)
    } else {
        ladder.iter().rev().copied().find(|&v| v < cur)
    };
    next.unwrap_or(cur)
}

impl CavaView {
    /// Pull hand-edited values into the supported ranges.
    ///
    /// ```
    /// use ferrosonic::cava_view::CavaView;
    /// let v = CavaView { bands: 3, low_hz: 1, high_hz: 99999, axes: true }.clamped();
    /// assert_eq!((v.bands, v.low_hz, v.high_hz), (8, 10, 24000));
    /// ```
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            bands: if self.bands == 0 {
                0
            } else {
                self.bands.clamp(MIN_BANDS, MAX_BANDS)
            },
            low_hz: self
                .low_hz
                .clamp(LOW_FREQS[0], LOW_FREQS[LOW_FREQS.len() - 1]),
            high_hz: self
                .high_hz
                .clamp(HIGH_FREQS[0], HIGH_FREQS[HIGH_FREQS.len() - 1]),
            axes: self.axes,
        }
    }

    /// Band count one step in `dir`: auto, then 8 to 256 in steps of 8.
    #[must_use]
    pub fn step_bands(self, dir: i32) -> u16 {
        if dir > 0 {
            if self.bands == 0 {
                MIN_BANDS
            } else {
                self.bands.saturating_add(BANDS_STEP).min(MAX_BANDS)
            }
        } else if self.bands <= MIN_BANDS {
            0
        } else {
            (self.bands - BANDS_STEP).max(MIN_BANDS)
        }
    }

    /// Low cutoff one step in `dir` along the preset ladder.
    #[must_use]
    pub fn step_low(self, dir: i32) -> u32 {
        step_ladder(self.low_hz, &LOW_FREQS, dir)
    }

    /// High cutoff one step in `dir` along the preset ladder.
    #[must_use]
    pub fn step_high(self, dir: i32) -> u32 {
        step_ladder(self.high_hz, &HIGH_FREQS, dir)
    }

    /// Band count as shown in Settings: "Auto" or the number.
    #[must_use]
    pub fn bands_text(self) -> String {
        if self.bands == 0 {
            "Auto".to_string()
        } else {
            self.bands.to_string()
        }
    }

    /// Columns left for the bars once the level axis takes its gutter.
    #[must_use]
    pub const fn plot_width(self, total: u16) -> u16 {
        if self.axes {
            total.saturating_sub(LEVEL_GUTTER)
        } else {
            total
        }
    }
}

/// Bands, bar width and total columns cava draws for a given plot width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BandLayout {
    /// Bands drawn.
    pub bands: u16,
    /// Columns per band.
    pub bar_width: u16,
    /// Columns the bars cover: `bands * bar_width`.
    pub cols: u16,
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
    let n = if bands == 0 {
        plot_w
    } else {
        bands.min(plot_w)
    };
    if n == 0 {
        return BandLayout {
            bands: 0,
            bar_width: 1,
            cols: 0,
        };
    }
    let bar_width = (plot_w / n).max(1);
    BandLayout {
        bands: n,
        bar_width,
        cols: n * bar_width,
    }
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
        let centre = band * layout.bar_width + layout.bar_width / 2;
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
    fn clamped_keeps_auto_and_pulls_the_rest_in_range() {
        let v = CavaView {
            bands: 0,
            low_hz: 1,
            high_hz: 5,
            axes: true,
        }
        .clamped();
        assert_eq!((v.bands, v.low_hz, v.high_hz, v.axes), (0, 10, 2000, true));
        let v = CavaView {
            bands: 900,
            low_hz: 9000,
            high_hz: 90000,
            axes: false,
        }
        .clamped();
        assert_eq!((v.bands, v.low_hz, v.high_hz), (256, 500, 24000));
    }

    #[test]
    fn band_steps_walk_auto_then_eights() {
        let at = |bands| CavaView {
            bands,
            ..CavaView::default()
        };
        assert_eq!(at(0).step_bands(1), 8);
        assert_eq!(at(8).step_bands(-1), 0);
        assert_eq!(at(0).step_bands(-1), 0);
        assert_eq!(at(64).step_bands(1), 72);
        assert_eq!(at(256).step_bands(1), 256);
        assert_eq!(at(12).step_bands(-1), 8);
    }

    #[test]
    fn frequency_steps_follow_the_ladders_and_stop_at_the_ends() {
        let v = CavaView::default();
        assert_eq!(v.step_low(1), 20);
        assert_eq!(v.step_low(-1), 10);
        assert_eq!(v.step_high(1), 20000);
        assert_eq!(v.step_high(-1), 16000);
        let at_20k = CavaView {
            high_hz: 20000,
            ..v
        };
        assert_eq!(at_20k.step_high(1), 22000);
        let top = CavaView {
            low_hz: 500,
            high_hz: 24000,
            ..v
        };
        assert_eq!(top.step_low(1), 500);
        assert_eq!(top.step_high(1), 24000);
        assert_eq!(top.step_high(-1), 22000);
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
