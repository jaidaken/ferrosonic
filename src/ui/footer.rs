//! Footer keybind hints + status.

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::Widget,
};

use crate::app::state::{Notification, Page};
use crate::ui::theme::ThemeColors;

/// Footer bar widget: shortcuts, sample rate, repeat mode, notifications.
pub struct Footer<'a> {
    page: Page,
    sample_rate: Option<u32>,
    notification: Option<&'a Notification>,
    repeat_mode: crate::config::RepeatMode,
    lyrics_open: bool,
    colors: ThemeColors,
}

impl<'a> Footer<'a> {
    /// Footer for `page` with the theme palette.
    #[must_use]
    pub const fn new(page: Page, colors: ThemeColors) -> Self {
        Self {
            page,
            sample_rate: None,
            notification: None,
            repeat_mode: crate::config::RepeatMode::Off,
            lyrics_open: false,
            colors,
        }
    }

    /// Builder: show the active sample rate.
    #[must_use]
    pub const fn sample_rate(mut self, rate: Option<u32>) -> Self {
        self.sample_rate = rate;
        self
    }

    /// Builder: show a transient notification.
    #[must_use]
    pub const fn notification(mut self, notification: Option<&'a Notification>) -> Self {
        self.notification = notification;
        self
    }

    /// Builder: show the repeat mode indicator.
    #[must_use]
    pub const fn repeat_mode(mut self, mode: crate::config::RepeatMode) -> Self {
        self.repeat_mode = mode;
        self
    }

    /// Builder: the lyrics view covers the page, so show its keys.
    #[must_use]
    pub const fn lyrics_open(mut self, open: bool) -> Self {
        self.lyrics_open = open;
        self
    }

    fn global_keybinds(&self) -> Vec<(String, String)> {
        let repeat_label = format!("Repeat ({})", self.repeat_mode.label());
        // `n: Star playing` is shown on the page row next to
        // `m: Star selected` for music pages; on Server / Settings
        // it lives here on the global row so it's still visible.
        let mut v = vec![
            ("q".into(), "Quit".into()),
            ("p/Space".into(), "Pause".into()),
            ("h".into(), "Prev".into()),
            ("l".into(), "Next".into()),
            ("y".into(), "Lyrics".into()),
            ("r".into(), repeat_label),
            ("-/+".into(), "Volume".into()),
            ("Shift+T".into(), "Shuffle library".into()),
        ];
        if matches!(self.page, Page::Server | Page::Settings) {
            v.push(("n".into(), "Star playing".into()));
            v.push(("N".into(), "Rate playing".into()));
        }
        v
    }

    fn page_keybinds(&self) -> Vec<(String, String)> {
        let s = |k: &str, d: &str| (k.to_string(), d.to_string());
        if self.lyrics_open {
            return vec![s("y/Esc", "Close lyrics"), s("j/k", "Scroll")];
        }
        match self.page {
            Page::QuickPlay => vec![
                s("n", "Star playing"),
                s("m", "Star selected"),
                s("Enter", "Play"),
                s("N/*", "Rate playing/selected"),
            ],
            Page::Library => vec![
                s("n", "Star playing"),
                s("m", "Star selected"),
                s("/", "Search"),
                s("←/→", "Focus"),
                s("v", "Albums/Artists"),
                s("f", "Library"),
                s("s", "Sort"),
                s("e", "Add"),
                s("i", "Add next"),
                s("t", "Shuffle"),
                s("Enter", "Play"),
                s("N/*", "Rate playing/selected"),
            ],
            Page::Queue => vec![
                s("n", "Star playing"),
                s("m", "Star selected"),
                s("d", "Remove"),
                s("J/K", "Move"),
                s("t", "Shuffle"),
                s("s", "Save playlist"),
                s("c", "Clear history"),
                s("Enter", "Play"),
                s("N/*", "Rate playing/selected"),
            ],
            Page::Playlists => vec![
                s("Enter", "Play"),
                s("e/i", "Queue"),
                s("a", "→ Playlist"),
                s("R", "Rename"),
                s("D", "Delete"),
                s("d", "Remove"),
                s("J/K", "Reorder"),
                s("t", "Shuffle"),
                s("m", "Star"),
                s("N/*", "Rate playing/selected"),
            ],
            Page::Server => vec![
                s("Tab", "Next field"),
                s("Enter", "Test/Save"),
                s("Ctrl+R", "Refresh"),
            ],
            Page::Settings => vec![s("←/→/Enter", "Change")],
        }
    }
}

fn render_binds<'a>(binds: &[(String, String)], colors: &ThemeColors) -> Line<'a> {
    let mut spans = Vec::new();
    for (i, (key, desc)) in binds.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" │ ", Style::default().fg(colors.secondary)));
        }
        spans.push(Span::styled(
            key.clone(),
            Style::default().fg(colors.accent),
        ));
        spans.push(Span::raw(":"));
        spans.push(Span::styled(
            desc.clone(),
            Style::default().fg(colors.muted),
        ));
    }
    Line::from(spans)
}

impl Widget for Footer<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.height < 1 {
            return;
        }

        // Right column is wider than the sample rate so notifications
        // (which share it on row 1) have room without truncation.
        let chunks = Layout::horizontal([Constraint::Min(40), Constraint::Length(40)]).split(area);
        let left = chunks[0];
        let right = chunks[1];

        // Keybinds always render — notifications no longer hide them.
        let global_line = render_binds(&self.global_keybinds(), &self.colors);
        buf.set_line(left.x, left.y, &global_line, left.width);
        if area.height >= 2 {
            let page_line = render_binds(&self.page_keybinds(), &self.colors);
            buf.set_line(left.x, left.y + 1, &page_line, left.width);
        }

        if let Some(rate) = self.sample_rate {
            let khz = f64::from(rate) / 1000.0;
            // Exact integer-value check; floor() is exact, an epsilon compare would be wrong.
            #[allow(clippy::float_cmp)]
            let rate_str = if khz == khz.floor() {
                {
                    // f64->u32 `as` saturates; khz is a positive sample-rate/1000.
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let khz_int = khz as u32;
                    format!("{khz_int}kHz")
                }
            } else {
                format!("{khz:.1}kHz")
            };
            let x = right.x
                + right
                    .width
                    .saturating_sub(crate::num::u16_sat(rate_str.len()));
            buf.set_string(
                x,
                right.y,
                &rate_str,
                Style::default().fg(self.colors.success),
            );
        }

        // Notification: row 1, right-aligned under the sample rate.
        // Truncated to the right column's width so it can't bleed
        // back over the page keybinds.
        if area.height >= 2 {
            if let Some(notif) = self.notification {
                let style = if notif.is_error {
                    Style::default().fg(self.colors.error)
                } else {
                    Style::default().fg(self.colors.success)
                };
                let msg: String = notif.message.chars().take(right.width as usize).collect();
                let msg_len = crate::num::u16_sat(msg.chars().count());
                let x = right.x + right.width.saturating_sub(msg_len);
                buf.set_string(x, right.y + 1, &msg, style);
            }
        }
    }
}
