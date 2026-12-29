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
use crate::app::settings_rows::{SettingsField, SettingsRow, SettingsSection};
use crate::app::state::{AppState, SettingsState};
use crate::cava_view::CavaOption;
use crate::ui::theme::ThemeColors;

/// Render the Settings page.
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

    // Ordered lines; None is a blank spacer. Rendered top-down within the area,
    // stopping before the help line, so a short area degrades, not blanks.
    let mut lines: Vec<Option<SettingsRow>> = Vec::new();
    for row in settings.rows() {
        if matches!(row, SettingsRow::Section(_)) && !lines.is_empty() {
            lines.push(None);
        }
        lines.push(Some(row));
    }

    let row_limit = inner.y + inner.height.saturating_sub(1);
    // Scroll so the selected row stays visible when the panel is too short.
    let visible = (row_limit - inner.y) as usize;
    let sel_line = lines
        .iter()
        .position(|l| *l == Some(settings.selected))
        .unwrap_or(0);
    let start = sel_line.saturating_sub(visible.saturating_sub(1));
    let buf = frame.buffer_mut();
    for (y, line) in (inner.y..row_limit).zip(lines.iter().skip(start)) {
        let at = Rect::new(inner.x, y, inner.width, 1);
        match *line {
            Some(SettingsRow::Section(section)) => {
                section_heading(buf, at, settings, section, cava_ok, &colors);
            }
            Some(row @ SettingsRow::Field(field)) => setting_row(
                buf,
                at,
                field.label(),
                &field_value(settings, field, cava_ok),
                settings.selected == row,
                &colors,
            ),
            None => {}
        }
    }

    let help_text = settings_help_text(settings.selected, cava_ok, &state.client.keymap);
    let help = Paragraph::new(help_text).style(Style::default().fg(colors.muted));
    help.render(Rect::new(inner.x, row_limit, inner.width, 1), buf);
}

const fn on_off(v: bool) -> &'static str {
    if v {
        "On"
    } else {
        "Off"
    }
}

/// The value column of one row.
fn field_value(s: &SettingsState, field: SettingsField, cava_ok: bool) -> String {
    if field.needs_cava() && !cava_ok {
        return if field == SettingsField::Cava {
            "Off (cava not found)".to_string()
        } else {
            "N/A".to_string()
        };
    }
    match field {
        SettingsField::Theme => s.theme_name().to_string(),
        SettingsField::Cava => on_off(s.cava_enabled.is_on()).to_string(),
        SettingsField::CavaSize => format!("{}%", s.cava_size),
        SettingsField::CavaAxes => on_off(s.cava_view.axes).to_string(),
        SettingsField::CavaColors => s.cava_colors_text().to_string(),
        SettingsField::CavaOption(opt) => s.cava_option_text(opt),
        SettingsField::CoverArt => on_off(s.cover_art.is_on()).to_string(),
        SettingsField::CoverArtSize => format!("{} rows", s.cover_art_size),
        SettingsField::Repeat => match s.repeat_mode {
            crate::config::RepeatMode::Off => "Off",
            crate::config::RepeatMode::One => "One",
            crate::config::RepeatMode::All => "All",
        }
        .to_string(),
        SettingsField::AutoContinue => on_off(s.auto_continue.is_on()).to_string(),
        SettingsField::Scrobble => on_off(s.scrobble.is_on()).to_string(),
        SettingsField::ReplayGain => s.replay_gain.label().to_string(),
        SettingsField::ReplayGainPreamp => format!("{:+} dB", s.replay_gain_preamp),
        SettingsField::QueueFilter => on_off(s.queue_filter.is_on()).to_string(),
        SettingsField::Daemon => on_off(s.daemon_enabled.is_on()).to_string(),
        SettingsField::Notifications => on_off(s.notifications.is_on()).to_string(),
    }
}

/// Help-line text for the selected row.
fn settings_help_text(row: SettingsRow, cava_ok: bool, keymap: &Keymap) -> String {
    let arrows = keymap.first_labels(&[Action::SettingDecrease, Action::SettingIncrease], " ");
    let change = or_list(
        keymap.labels(Action::SettingDecrease),
        keymap.labels(Action::SettingIncrease),
    );
    let field = match row {
        SettingsRow::Section(_) => {
            let toggle = or_list(Vec::new(), keymap.labels(Action::SettingIncrease));
            return format!("{toggle} to open or close this section");
        }
        SettingsRow::Field(f) if f.needs_cava() && !cava_ok => {
            return "cava is not installed on this system".to_string();
        }
        SettingsRow::Field(f) => f,
    };
    match field {
        SettingsField::Theme => format!("{change} to change theme (auto-saves)"),
        SettingsField::Cava => format!("{change} to toggle cava visualizer (auto-saves)"),
        SettingsField::CavaSize => format!("{arrows} to adjust cava size (10%-80%, step 5)"),
        SettingsField::CavaAxes => {
            format!("{change} to toggle axes (level is relative to the loudest bar, not dB)")
        }
        SettingsField::CavaColors => {
            format!("{change} to pick the colors (auto / theme / cava config)")
        }
        SettingsField::CavaOption(opt) => {
            let reset = keymap.first_labels(&[Action::SettingReset], " ");
            format!("{arrows} {}; {reset} = cava config", option_help(opt))
        }
        SettingsField::CoverArt => {
            format!("{change} to toggle cover art in the now-playing section")
        }
        SettingsField::CoverArtSize => {
            format!("{arrows} to adjust now-playing height when art is visible (8-24 rows, step 2)")
        }
        SettingsField::Repeat => format!("{change} to cycle repeat mode (off / one / all)"),
        SettingsField::AutoContinue => {
            format!("{change} to toggle auto-continue (random songs when queue ends)")
        }
        SettingsField::Scrobble => {
            format!("{change} to toggle scrobbling (report plays to the server)")
        }
        SettingsField::ReplayGain => {
            format!("{change} to cycle ReplayGain (off / track / album); on is not bit-perfect")
        }
        SettingsField::ReplayGainPreamp => {
            format!("{arrows} to adjust the ReplayGain preamp (-15 to +15 dB, step 1)")
        }
        SettingsField::QueueFilter => {
            format!("{change} to toggle the QueueFilter rules from config.toml (bulk adds skip matches)")
        }
        SettingsField::Daemon => {
            format!("{change} to toggle background daemon (takes effect on next launch)")
        }
        SettingsField::Notifications => {
            format!("{change} to toggle desktop notifications on track change")
        }
    }
}

const fn option_help(opt: CavaOption) -> &'static str {
    match opt {
        CavaOption::Bands => "band count (Auto, 8-256)",
        CavaOption::LowFreq => "lowest frequency (10-500 Hz)",
        CavaOption::HighFreq => "highest frequency (2-24 kHz)",
        CavaOption::BarWidth => "columns per bar (Auto, 1-8)",
        CavaOption::BarSpacing => "columns between bars (0-4)",
        CavaOption::Orientation => "side the bars grow from",
        CavaOption::Stereo => "left and right channels apart",
        CavaOption::Reverse => "high frequencies first",
        CavaOption::Framerate => "frame rate (15-144)",
        CavaOption::Autosens => "automatic sensitivity",
        CavaOption::Sensitivity => "sensitivity (10-500%)",
        CavaOption::NoiseReduction => "0% fast, 100% smooth",
        CavaOption::Monstercat => "smooth bars into peaks",
        CavaOption::Waves => "smooth bars into waves",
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

fn section_heading(
    buf: &mut Buffer,
    area: Rect,
    settings: &SettingsState,
    section: SettingsSection,
    cava_ok: bool,
    colors: &ThemeColors,
) {
    let closed = settings.closed.contains(&section);
    let mut style = Style::default()
        .fg(colors.accent)
        .add_modifier(Modifier::BOLD);
    if settings.selected == SettingsRow::Section(section) {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let arrow = if closed { '▸' } else { '▾' };
    let mut spans = vec![Span::styled(format!("{arrow} {}", section.label()), style)];
    if closed && section == SettingsSection::Visualizer {
        spans.push(Span::styled(
            format!("  {}", field_value(settings, SettingsField::Cava, cava_ok)),
            Style::default().fg(colors.muted),
        ));
    }
    Paragraph::new(Line::from(spans)).render(area, buf);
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
    use super::{settings_help_text, SettingsField, SettingsSection};
    use crate::app::keys::{Action, Keymap};
    use crate::app::settings_rows::SettingsRow;
    use crate::config::{KeyValue, KeysConfig};

    #[test]
    fn help_text_gates_cava_rows_on_availability() {
        let map = Keymap::default();
        for field in SettingsSection::Visualizer.fields() {
            assert!(settings_help_text(field.into(), false, &map).contains("not installed"));
            assert!(!settings_help_text(field.into(), true, &map).contains("not installed"));
        }
        assert!(
            !settings_help_text(SettingsField::Theme.into(), false, &map).contains("not installed")
        );
    }

    #[test]
    fn every_label_fits_its_column_and_help_fits_80_columns() {
        for section in SettingsSection::ALL {
            for field in section.fields() {
                assert!(
                    field.label().len() < usize::from(super::LABEL_COL_WIDTH),
                    "{field:?}"
                );
                if matches!(field, SettingsField::CavaOption(_)) {
                    let help = settings_help_text(field.into(), true, &Keymap::default());
                    assert!(help.chars().count() <= 78, "{help}");
                }
            }
        }
    }

    #[test]
    fn heading_help_names_the_toggle_keys() {
        let row = SettingsRow::Section(SettingsSection::Visualizer);
        assert_eq!(
            settings_help_text(row, false, &Keymap::default()),
            "→ or Enter to open or close this section"
        );
    }

    #[test]
    fn help_text_names_the_active_keys() {
        assert_eq!(
            settings_help_text(SettingsField::Theme.into(), true, &Keymap::default()),
            "← → or Enter to change theme (auto-saves)"
        );
        assert_eq!(
            settings_help_text(SettingsField::CavaSize.into(), true, &Keymap::default()),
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
            settings_help_text(SettingsField::Theme.into(), true, &map),
            "a d or x to change theme (auto-saves)"
        );
        assert_eq!(
            settings_help_text(SettingsField::CavaSize.into(), true, &map),
            "a d to adjust cava size (10%-80%, step 5)"
        );
    }
}
