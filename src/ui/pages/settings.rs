//! Settings page.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget},
    Frame,
};

use crate::app::keys::{Action, Keymap};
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
    let view = settings.cava_view;
    let cava_extra = |text: String| if cava_ok { text } else { "N/A".into() };
    let bands_val = cava_extra(view.bands_text());
    let low_val = cava_extra(format!("{} Hz", view.low_hz));
    let high_val = cava_extra(format!("{} Hz", view.high_hz));
    let axes_val = cava_extra(if view.axes { "On" } else { "Off" }.to_string());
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
            label: "Cava Bands",
            value: bands_val,
            idx: 3,
        },
        Item::Row {
            label: "Cava Low Freq",
            value: low_val,
            idx: 4,
        },
        Item::Row {
            label: "Cava High Freq",
            value: high_val,
            idx: 5,
        },
        Item::Row {
            label: "Cava Axes",
            value: axes_val,
            idx: 6,
        },
        Item::Row {
            label: "Cover Art",
            value: cover_val,
            idx: 7,
        },
        Item::Row {
            label: "Cover Art Size",
            value: cover_size_val,
            idx: 8,
        },
        Item::Gap,
        Item::Heading("Playback"),
        Item::Row {
            label: "Repeat",
            value: repeat_val,
            idx: 9,
        },
        Item::Row {
            label: "Auto-continue",
            value: auto_val,
            idx: 10,
        },
        Item::Row {
            label: "Scrobble",
            value: scrobble_val,
            idx: 11,
        },
        Item::Row {
            label: "ReplayGain",
            value: replay_gain_val,
            idx: 12,
        },
        Item::Row {
            label: "ReplayGain Preamp",
            value: replay_gain_preamp_val,
            idx: 13,
        },
        Item::Row {
            label: "Queue Filter",
            value: queue_filter_val,
            idx: 14,
        },
        Item::Gap,
        Item::Heading("System"),
        Item::Row {
            label: "Daemon",
            value: daemon_val,
            idx: 15,
        },
        Item::Row {
            label: "Notifications",
            value: notifications_val,
            idx: 16,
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

    let help_text = settings_help_text(sel, cava_ok, &state.client.keymap);
    let help_y = inner.y + inner.height.saturating_sub(1);
    let help = Paragraph::new(help_text).style(Style::default().fg(colors.muted));
    help.render(
        Rect::new(inner.x, help_y, inner.width, 1),
        frame.buffer_mut(),
    );
}

/// Help-line text for the selected settings field. Indices MUST track the
/// `Item::Row { idx }` order in `render`: 11 Scrobble, 12 gain mode, 13 gain preamp, 14 Queue Filter, 15 Daemon, 16 Notifications.
// Each setting's cava-ok/not-installed cases kept adjacent; merging would split setting 2.
#[allow(clippy::match_same_arms)]
fn settings_help_text(sel: usize, cava_ok: bool, keymap: &Keymap) -> String {
    let arrows = keymap.first_labels(&[Action::SettingDecrease, Action::SettingIncrease], " ");
    let change = or_list(
        keymap.labels(Action::SettingDecrease),
        keymap.labels(Action::SettingIncrease),
    );
    match sel {
        0 => format!("{change} to change theme (auto-saves)"),
        1 if cava_ok => format!("{change} to toggle cava visualizer (auto-saves)"),
        1 => "cava is not installed on this system".to_string(),
        2 if cava_ok => format!("{arrows} to adjust cava size (10%-80%, step 5)"),
        2 => "cava is not installed on this system".to_string(),
        3 if cava_ok => format!("{arrows} to set the band count (Auto, or 8-256 in steps of 8)"),
        4 if cava_ok => format!("{arrows} to set the lowest frequency shown (10 Hz-500 Hz)"),
        5 if cava_ok => format!("{arrows} to set the highest frequency shown (2 kHz-20 kHz)"),
        6 if cava_ok => {
            format!("{change} to toggle axes (level is relative to the loudest bar, not dB)")
        }
        3..=6 => "cava is not installed on this system".to_string(),
        7 => format!("{change} to toggle cover art in the now-playing section"),
        8 => {
            format!("{arrows} to adjust now-playing height when art is visible (8-24 rows, step 2)")
        }
        9 => format!("{change} to cycle repeat mode (off / one / all)"),
        10 => format!("{change} to toggle auto-continue (random songs when queue ends)"),
        11 => format!("{change} to toggle scrobbling (report plays to the server)"),
        12 => format!("{change} to cycle ReplayGain (off / track / album); on is not bit-perfect"),
        13 => format!("{arrows} to adjust the ReplayGain preamp (-15 to +15 dB, step 1)"),
        14 => {
            format!("{change} to toggle the QueueFilter rules from config.toml (bulk adds skip matches)")
        }
        15 => format!("{change} to toggle background daemon (takes effect on next launch)"),
        16 => format!("{change} to toggle desktop notifications on track change"),
        _ => String::new(),
    }
}

/// "← → or Enter": every key of both actions, the last one after "or".
fn or_list(left: Vec<String>, right: Vec<String>) -> String {
    let mut all = left;
    for k in right {
        if !all.contains(&k) {
            all.push(k);
        }
    }
    match all.split_last() {
        None => "(unbound)".to_string(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(" ")),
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
    use crate::app::keys::{Action, Keymap};
    use crate::config::{KeyValue, KeysConfig};

    #[test]
    fn help_text_tracks_each_field_index() {
        assert!(
            settings_help_text(10, true, &Keymap::default()).contains("auto-continue"),
            "idx 10 is Auto-continue"
        );
        assert!(
            settings_help_text(11, true, &Keymap::default()).contains("scrobbling"),
            "idx 11 is Scrobble, not the daemon row"
        );
        assert!(
            settings_help_text(12, true, &Keymap::default()).contains("ReplayGain (off"),
            "idx 12 is ReplayGain"
        );
        assert!(
            settings_help_text(13, true, &Keymap::default()).contains("preamp"),
            "idx 13 is the ReplayGain preamp"
        );
        assert!(
            settings_help_text(14, true, &Keymap::default()).contains("QueueFilter"),
            "idx 14 is Queue Filter"
        );
        assert!(
            settings_help_text(15, true, &Keymap::default()).contains("daemon"),
            "idx 15 is Daemon"
        );
        assert!(
            settings_help_text(16, true, &Keymap::default()).contains("notifications"),
            "idx 16 is Desktop Notifications"
        );
        assert_eq!(
            settings_help_text(17, true, &Keymap::default()),
            "",
            "no field beyond Notifications"
        );
    }

    #[test]
    fn help_text_gates_cava_rows_on_availability() {
        assert!(settings_help_text(1, true, &Keymap::default()).contains("cava visualizer"));
        assert!(settings_help_text(1, false, &Keymap::default()).contains("not installed"));
        assert!(settings_help_text(2, false, &Keymap::default()).contains("not installed"));
        for sel in 3..=6 {
            assert!(settings_help_text(sel, false, &Keymap::default()).contains("not installed"));
            assert!(!settings_help_text(sel, true, &Keymap::default()).contains("not installed"));
        }
    }

    #[test]
    fn help_text_names_the_active_keys() {
        assert_eq!(
            settings_help_text(0, true, &Keymap::default()),
            "← → or Enter to change theme (auto-saves)"
        );
        assert_eq!(
            settings_help_text(2, true, &Keymap::default()),
            "← → to adjust cava size (10%-80%, step 5)"
        );
        let mut cfg = KeysConfig::new();
        cfg.insert("setting_decrease".into(), KeyValue::One("a".into()));
        cfg.insert(
            "setting_increase".into(),
            KeyValue::Many(vec!["d".into(), "x".into()]),
        );
        let (map, warnings) = Keymap::from_config(&cfg);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(map.labels(Action::SettingIncrease), ["d", "x"]);
        assert_eq!(
            settings_help_text(0, true, &map),
            "a d or x to change theme (auto-saves)"
        );
        assert_eq!(
            settings_help_text(2, true, &map),
            "a d to adjust cava size (10%-80%, step 5)"
        );
    }
}
