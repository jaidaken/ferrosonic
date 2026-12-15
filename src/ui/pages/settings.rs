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
    let daemon_val = if settings.daemon_enabled { "On" } else { "Off" }.to_string();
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
        Item::Gap,
        Item::Heading("System"),
        Item::Row {
            label: "Daemon",
            value: daemon_val,
            idx: 8,
        },
        Item::Row {
            label: "Notifications",
            value: notifications_val,
            idx: 9,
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
/// `Item::Row { idx }` order in `render`: 7 Scrobble, 8 Daemon, 9 Notifications.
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
        3 => format!("{change} to toggle cover art in the now-playing section"),
        4 => {
            format!("{arrows} to adjust now-playing height when art is visible (8-24 rows, step 2)")
        }
        5 => format!("{change} to cycle repeat mode (off / one / all)"),
        6 => format!("{change} to toggle auto-continue (random songs when queue ends)"),
        7 => format!("{change} to toggle scrobbling (report plays to the server)"),
        8 => format!("{change} to toggle background daemon (takes effect on next launch)"),
        9 => format!("{change} to toggle desktop notifications on track change"),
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
            settings_help_text(6, true, &Keymap::default()).contains("auto-continue"),
            "idx 6 is Auto-continue"
        );
        assert!(
            settings_help_text(7, true, &Keymap::default()).contains("scrobbling"),
            "idx 7 is Scrobble, not the daemon row"
        );
        assert!(
            settings_help_text(8, true, &Keymap::default()).contains("daemon"),
            "idx 8 is Daemon"
        );
        assert!(
            settings_help_text(9, true, &Keymap::default()).contains("notifications"),
            "idx 9 is Desktop Notifications"
        );
        assert_eq!(
            settings_help_text(10, true, &Keymap::default()),
            "",
            "no field beyond Notifications"
        );
    }

    #[test]
    fn help_text_gates_cava_rows_on_availability() {
        assert!(settings_help_text(1, true, &Keymap::default()).contains("cava visualizer"));
        assert!(settings_help_text(1, false, &Keymap::default()).contains("not installed"));
        assert!(settings_help_text(2, false, &Keymap::default()).contains("not installed"));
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
