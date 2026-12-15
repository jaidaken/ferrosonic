//! Settings page.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget},
    Frame,
};

use crate::app::state::AppState;
use crate::ui::theme::ThemeColors;

/// One row of the settings list; `Gap` is a blank spacer line.
enum Item {
    Heading(&'static str),
    Row {
        label: &'static str,
        value: String,
        idx: usize,
    },
    Gap,
}

/// Render the Settings page.
// Cohesive single match/render; splitting would fragment one logical unit.
#[allow(clippy::too_many_lines)]
pub fn render(frame: &mut Frame<'_>, area: Rect, state: &AppState<'_>) {
    let colors = *state.client.settings_state.theme_colors();

    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Settings ")
        .border_style(Style::default().fg(colors.border_focused));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height == 0 {
        return;
    }

    let settings = &state.client.settings_state;
    let cava_ok = state.client.cava_available;
    let sel = settings.selected_field;

    let theme_val = settings.theme_name().to_string();
    let cava_val = if !cava_ok {
        "Off (cava not found)".to_string()
    } else if settings.cava_enabled {
        "On".into()
    } else {
        "Off".into()
    };
    let cava_size_val = if cava_ok {
        format!("{}%", settings.cava_size)
    } else {
        "N/A".into()
    };
    let cover_val = if settings.cover_art { "On" } else { "Off" }.to_string();
    let cover_size_val = format!("{} rows", settings.cover_art_size);
    let repeat_val = match settings.repeat_mode {
        crate::config::RepeatMode::Off => "Off",
        crate::config::RepeatMode::One => "One",
        crate::config::RepeatMode::All => "All",
    }
    .to_string();
    let auto_val = if settings.auto_continue { "On" } else { "Off" }.to_string();
    let scrobble_val = if settings.scrobble { "On" } else { "Off" }.to_string();
    let replay_gain_val = settings.replay_gain.label().to_string();
    let replay_gain_preamp_val = format!("{:+} dB", settings.replay_gain_preamp);
    let daemon_val = if settings.daemon_enabled { "On" } else { "Off" }.to_string();
    let queue_filter_val = if settings.queue_filter { "On" } else { "Off" }.to_string();
    let notifications_val = if settings.notifications { "On" } else { "Off" }.to_string();

    let x = inner.x;
    let w = inner.width;

    // Ordered rows; Gap is a blank spacer. Rendered top-down within the area,
    // stopping before the help line, so a short area degrades, not blanks.
    let items = [
        Item::Heading("Display"),
        Item::Row {
            label: "Theme",
            value: theme_val,
            idx: 0,
        },
        Item::Gap,
        Item::Heading("Now Playing"),
        Item::Row {
            label: "Cava Visualizer",
            value: cava_val,
            idx: 1,
        },
        Item::Row {
            label: "Cava Size",
            value: cava_size_val,
            idx: 2,
        },
        Item::Row {
            label: "Cover Art",
            value: cover_val,
            idx: 3,
        },
        Item::Row {
            label: "Cover Art Size",
            value: cover_size_val,
            idx: 4,
        },
        Item::Gap,
        Item::Heading("Playback"),
        Item::Row {
            label: "Repeat",
            value: repeat_val,
            idx: 5,
        },
        Item::Row {
            label: "Auto-continue",
            value: auto_val,
            idx: 6,
        },
        Item::Row {
            label: "Scrobble",
            value: scrobble_val,
            idx: 7,
        },
        Item::Row {
            label: "ReplayGain",
            value: replay_gain_val,
            idx: 8,
        },
        Item::Row {
            label: "ReplayGain Preamp",
            value: replay_gain_preamp_val,
            idx: 9,
        },
        Item::Row {
            label: "Queue Filter",
            value: queue_filter_val,
            idx: 10,
        },
        Item::Gap,
        Item::Heading("System"),
        Item::Row {
            label: "Daemon",
            value: daemon_val,
            idx: 11,
        },
        Item::Row {
            label: "Notifications",
            value: notifications_val,
            idx: 12,
        },
    ];

    {
        let row_limit = inner.y + inner.height.saturating_sub(1);
        // Scroll so the selected row stays visible when the panel is too short.
        let visible = (row_limit - inner.y) as usize;
        let sel_idx = items
            .iter()
            .position(|it| matches!(it, Item::Row { idx, .. } if *idx == sel))
            .unwrap_or(0);
        let start = sel_idx.saturating_sub(visible.saturating_sub(1));
        let buf = frame.buffer_mut();
        for (y, item) in (inner.y..).zip(items.iter().skip(start)) {
            if y >= row_limit {
                break;
            }
            match item {
                Item::Heading(h) => section_heading(buf, Rect::new(x, y, w, 1), h, &colors),
                Item::Row { label, value, idx } => {
                    setting_row(
                        buf,
                        Rect::new(x, y, w, 1),
                        label,
                        value,
                        sel == *idx,
                        &colors,
                    );
                }
                Item::Gap => {}
            }
        }
    }

    let help_text = settings_help_text(sel, cava_ok);
    let help_y = inner.y + inner.height.saturating_sub(1);
    let help = Paragraph::new(help_text).style(Style::default().fg(colors.muted));
    help.render(
        Rect::new(inner.x, help_y, inner.width, 1),
        frame.buffer_mut(),
    );
}

/// Help-line text for the selected settings field. Indices MUST track the
/// `Item::Row { idx }` order in `render`: 7 Scrobble, 8 gain mode, 9 gain preamp, 10 Queue Filter, 11 Daemon, 12 Notifications.
// Each setting's cava-ok/not-installed cases kept adjacent; merging would split setting 2.
#[allow(clippy::match_same_arms)]
const fn settings_help_text(sel: usize, cava_ok: bool) -> &'static str {
    match sel {
        0 => "← → or Enter to change theme (auto-saves)",
        1 if cava_ok => "← → or Enter to toggle cava visualizer (auto-saves)",
        1 => "cava is not installed on this system",
        2 if cava_ok => "← → to adjust cava size (10%-80%, step 5)",
        2 => "cava is not installed on this system",
        3 => "← → or Enter to toggle cover art in the now-playing section",
        4 => "← → to adjust now-playing height when art is visible (8-24 rows, step 2)",
        5 => "← → or Enter to cycle repeat mode (off / one / all)",
        6 => "← → or Enter to toggle auto-continue (random songs when queue ends)",
        7 => "← → or Enter to toggle scrobbling (report plays to the server)",
        8 => "← → or Enter to cycle ReplayGain (off / track / album); on is not bit-perfect",
        9 => "← → to adjust the ReplayGain preamp (-15 to +15 dB, step 1)",
        10 => {
            "← → or Enter to toggle the QueueFilter rules from config.toml (bulk adds skip matches)"
        }
        11 => "← → or Enter to toggle background daemon (takes effect on next launch)",
        12 => "← → or Enter to toggle desktop notifications on track change",
        _ => "",
    }
}

fn section_heading(buf: &mut Buffer, area: Rect, label: &str, colors: &ThemeColors) {
    let line = Line::from(vec![Span::styled(
        label.to_string(),
        Style::default()
            .fg(colors.accent)
            .add_modifier(Modifier::BOLD),
    )]);
    Paragraph::new(line).render(area, buf);
}

const LABEL_COL_WIDTH: u16 = 18;

fn setting_row(
    buf: &mut Buffer,
    area: Rect,
    label: &str,
    value: &str,
    selected: bool,
    colors: &ThemeColors,
) {
    let (marker, label_style, value_style) = if selected {
        (
            "▶ ",
            Style::default()
                .fg(colors.primary)
                .add_modifier(Modifier::BOLD),
            Style::default().fg(colors.accent),
        )
    } else {
        (
            "  ",
            Style::default().fg(colors.highlight_fg),
            Style::default().fg(colors.muted),
        )
    };

    // Pad label to LABEL_COL_WIDTH so values line up across rows.
    let padded_label = format!("{:<width$}", label, width = LABEL_COL_WIDTH as usize);

    let arrows = if selected {
        Span::styled("  ◀ ▶", Style::default().fg(colors.muted))
    } else {
        Span::raw("")
    };

    let line = Line::from(vec![
        Span::styled(marker.to_string(), label_style),
        Span::styled(padded_label, label_style),
        Span::styled(value.to_string(), value_style),
        arrows,
    ]);
    Paragraph::new(line).render(area, buf);
}

#[cfg(test)]
mod tests {
    use super::settings_help_text;

    #[test]
    fn help_text_tracks_each_field_index() {
        assert!(
            settings_help_text(6, true).contains("auto-continue"),
            "idx 6 is Auto-continue"
        );
        assert!(
            settings_help_text(7, true).contains("scrobbling"),
            "idx 7 is Scrobble, not the daemon row"
        );
        assert!(
            settings_help_text(8, true).contains("ReplayGain (off"),
            "idx 8 is ReplayGain"
        );
        assert!(
            settings_help_text(9, true).contains("preamp"),
            "idx 9 is the ReplayGain preamp"
        );
        assert!(
            settings_help_text(10, true).contains("QueueFilter"),
            "idx 10 is Queue Filter"
        );
        assert!(
            settings_help_text(11, true).contains("daemon"),
            "idx 11 is Daemon"
        );
        assert!(
            settings_help_text(12, true).contains("notifications"),
            "idx 12 is Desktop Notifications"
        );
        assert_eq!(
            settings_help_text(13, true),
            "",
            "no field beyond Notifications"
        );
    }

    #[test]
    fn help_text_gates_cava_rows_on_availability() {
        assert!(settings_help_text(1, true).contains("cava visualizer"));
        assert!(settings_help_text(1, false).contains("not installed"));
        assert!(settings_help_text(2, false).contains("not installed"));
    }
}
