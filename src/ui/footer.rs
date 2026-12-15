//! Footer keybind hints + status.

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::Widget,
};

use crate::app::keys::{Action, Keymap};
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
    keymap: &'a Keymap,
}

impl<'a> Footer<'a> {
    /// Footer for `page` with the theme palette, hinting the keys of `keymap`.
    #[must_use]
    pub const fn new(page: Page, colors: ThemeColors, keymap: &'a Keymap) -> Self {
        Self {
            page,
            sample_rate: None,
            notification: None,
            repeat_mode: crate::config::RepeatMode::Off,
            lyrics_open: false,
            colors,
            keymap,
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
        let k = self.keymap;
        let first = |a: &[Action]| k.first_labels(a, "/");
        // `n: Star playing` is shown on the page row next to
        // `m: Star selected` for music pages; on Server / Settings
        // it lives here on the global row so it's still visible.
        let mut v = vec![
            (k.all_labels(&[Action::Quit], "/"), "Quit".to_string()),
            (k.all_labels(&[Action::Pause], "/"), "Pause".to_string()),
            (first(&[Action::Prev]), "Prev".to_string()),
            (first(&[Action::Next]), "Next".to_string()),
            (first(&[Action::Lyrics]), "Lyrics".to_string()),
            (
                first(&[Action::Repeat]),
                format!("Repeat ({})", self.repeat_mode.label()),
            ),
            (
                first(&[Action::VolumeDown, Action::VolumeUp]),
                "Volume".to_string(),
            ),
            (
                first(&[Action::ShuffleLibrary]),
                "Shuffle library".to_string(),
            ),
            (first(&[Action::RandomAlbum]), "Random album".to_string()),
        ];
        if matches!(self.page, Page::Server | Page::Settings) {
            v.push((first(&[Action::StarPlaying]), "Star playing".to_string()));
            v.push((first(&[Action::RatePlaying]), "Rate playing".to_string()));
        }
        v.retain(|(keys, _)| !keys.is_empty());
        v
    }

    fn page_keybinds(&self) -> Vec<(String, String)> {
        let k = self.keymap;
        let first = |a: &[Action]| k.first_labels(a, "/");
        let play = (first(&[Action::Activate]), "Play");
        let star_playing = (first(&[Action::StarPlaying]), "Star playing");
        let star = (first(&[Action::StarSelected]), "Star selected");
        let rate = (
            first(&[Action::RatePlaying, Action::RateSelected]),
            "Rate playing/selected",
        );
        let rows: Vec<(String, &str)> = match self.page {
            _ if self.lyrics_open => vec![
                (
                    k.all_labels(&[Action::Lyrics, Action::LyricsClose], "/"),
                    "Close lyrics",
                ),
                (first(&[Action::Down, Action::Up]), "Scroll"),
            ],
            Page::QuickPlay => vec![star_playing, star, play, rate],
            Page::Library => vec![
                star_playing,
                star,
                (first(&[Action::Search]), "Search"),
                (first(&[Action::FocusLeft, Action::FocusRight]), "Focus"),
                (first(&[Action::ViewToggle]), "Albums/Artists"),
                (first(&[Action::FolderCycle]), "Library"),
                (first(&[Action::Sort]), "Sort"),
                (first(&[Action::Enqueue]), "Add"),
                (first(&[Action::PlayNext]), "Add next"),
                (first(&[Action::Shuffle]), "Shuffle"),
                play,
                rate,
            ],
            Page::Queue => vec![
                star_playing,
                star,
                (first(&[Action::Remove]), "Remove"),
                (first(&[Action::MoveDown, Action::MoveUp]), "Move"),
                (first(&[Action::Shuffle]), "Shuffle"),
                (first(&[Action::SavePlaylist]), "Save playlist"),
                (first(&[Action::ClearHistory]), "Clear history"),
                play,
                rate,
            ],
            Page::Playlists => vec![
                play,
                (first(&[Action::Enqueue, Action::PlayNext]), "Queue"),
                (first(&[Action::AddToPlaylist]), "→ Playlist"),
                (first(&[Action::RenamePlaylist]), "Rename"),
                (first(&[Action::DeletePlaylist]), "Delete"),
                (first(&[Action::Remove]), "Remove"),
                (first(&[Action::MoveDown, Action::MoveUp]), "Reorder"),
                (first(&[Action::Shuffle]), "Shuffle"),
                (first(&[Action::StarSelected]), "Star"),
                rate,
            ],
            Page::Server => vec![
                (first(&[Action::FocusNext]), "Next field"),
                (first(&[Action::Activate]), "Test/Save"),
                (first(&[Action::Refresh]), "Refresh"),
            ],
            Page::Settings => vec![(
                k.all_labels(&[Action::SettingDecrease, Action::SettingIncrease], "/"),
                "Change",
            )],
        };
        rows.into_iter()
            .filter(|(keys, _)| !keys.is_empty())
            .map(|(keys, caption)| (keys, caption.to_string()))
            .collect()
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

        // Keybinds always render : notifications no longer hide them.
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
