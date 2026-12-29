//! Cava audio visualizer widget — renders captured noncurses output

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    widgets::Widget,
};

use crate::app::state::{CavaColor, CavaRow};
use crate::cava_view::{freq_ticks, level_ticks, CavaOption, CavaPlan, LEVEL_GUTTER};

/// Widget painting the parsed cava frame into the buffer.
pub struct CavaWidget<'a> {
    screen: &'a [CavaRow],
    view: Option<(CavaPlan, Color)>,
}

impl<'a> CavaWidget<'a> {
    /// Widget over the latest parsed cava rows.
    #[must_use]
    pub const fn new(screen: &'a [CavaRow]) -> Self {
        Self { screen, view: None }
    }

    /// Centre the bars as cava laid them out and, when `view.axes` is set, draw the axes in `axis`.
    #[must_use]
    pub const fn with_view(mut self, view: CavaPlan, axis: Color) -> Self {
        self.view = Some((view, axis));
        self
    }
}

const fn cava_color_to_ratatui(c: CavaColor) -> Option<Color> {
    match c {
        CavaColor::Default => None,
        CavaColor::Indexed(i) => Some(Color::Indexed(i)),
        CavaColor::Rgb(r, g, b) => Some(Color::Rgb(r, g, b)),
    }
}

impl Widget for CavaWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 || self.screen.is_empty() {
            return;
        }

        let view = self.view.map(|(v, _)| v);
        // Too narrow for the gutter: the labels would spill into the next pane.
        let axes = view.is_some_and(|v| v.axes) && area.width > LEVEL_GUTTER;
        let gutter = if axes { LEVEL_GUTTER } else { 0 };
        let plot_w = area.width.saturating_sub(gutter);
        let bar_rows = area.height.saturating_sub(u16::from(axes));
        let pad = view.map_or(0, |v| {
            plot_w.saturating_sub(v.layout(plot_w, bar_rows).cols) / 2
        });
        let x0 = area.x + gutter + pad;

        for (row_idx, cava_row) in self.screen.iter().enumerate() {
            if row_idx >= bar_rows as usize {
                break;
            }
            let y = area.y + crate::num::u16_sat(row_idx);
            let mut x = x0;

            for span in &cava_row.spans {
                for ch in span.text.chars() {
                    if x >= area.x + area.width {
                        break;
                    }
                    let mut style = Style::default();
                    if let Some(fg) = cava_color_to_ratatui(span.fg) {
                        style = style.fg(fg);
                    }
                    if let Some(bg) = cava_color_to_ratatui(span.bg) {
                        style = style.bg(bg);
                    }
                    buf[(x, y)].set_char(ch).set_style(style);
                    x += 1;
                }
            }
        }

        if let (Some((view, color)), true) = (self.view, axes) {
            let style = Style::default().fg(color);
            let drawn = crate::num::u16_sat(self.screen.len()).min(bar_rows);
            for (row, label) in level_ticks(drawn) {
                let x =
                    area.x + (LEVEL_GUTTER - 1).saturating_sub(crate::num::u16_sat(label.len()));
                buf.set_string(x, area.y + row, label, style);
            }
            let layout = view.layout(plot_w, bar_rows);
            let y = area.y + area.height - 1;
            for (start, label) in freq_ticks(
                layout,
                view.get(CavaOption::LowFreq),
                view.get(CavaOption::HighFreq),
            ) {
                let x = x0 + start;
                if x + crate::num::u16_sat(label.len()) <= area.x + area.width {
                    buf.set_string(x, y, label, style);
                }
            }
        }
    }
}
