use crossterm::event::{self};

use crate::error::Error;

use super::keys::Action;
use super::paging;
use super::settings_rows::{SettingsField, SettingsRow};
use super::{App, DaemonRequest, Page, SettingsState};

impl App {
    // Cohesive single match/render; splitting would fragment one logical unit.
    #[allow(clippy::too_many_lines)]
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub(super) async fn handle_settings_key(&mut self, key: event::KeyEvent) -> Result<(), Error> {
        let mut change = None;
        // Read per key press: the file can change while the visualiser is off.
        let cava_user = self.load_cava_user();

        {
            let _ds = self.daemon_state.read().await;
            let mut cs = self.client_state.write().await;
            let row = cs.settings_state.selected;
            let rows = cs.settings_state.rows();
            let at = rows.iter().position(|&r| r == row).unwrap_or(0);
            let cava_ok = cs.cava_available;
            if cava_ok {
                cs.settings_state.cava_user = cava_user;
            }

            let act = cs.keymap.page_action(Page::Settings, &key);
            if let Some(jump) = act.and_then(Action::jump) {
                let height = paging::pane_rows(cs.layout.content);
                if let Some(to) = paging::jump_index(Some(at), rows.len(), height, jump) {
                    cs.settings_state.selected = rows[to];
                }
            }

            match act {
                Some(Action::Up) if at > 0 => {
                    cs.settings_state.selected = rows[at - 1];
                }
                Some(Action::Down) if at + 1 < rows.len() => {
                    cs.settings_state.selected = rows[at + 1];
                }
                Some(a @ (Action::SettingDecrease | Action::SettingIncrease)) => {
                    let step = if a == Action::SettingIncrease { 1 } else { -1 };
                    match row {
                        SettingsRow::Section(section) => {
                            let open = step > 0 && cs.settings_state.closed.contains(&section);
                            cs.settings_state.set_open(section, open);
                        }
                        SettingsRow::Field(field) if cava_ok || !field.needs_cava() => {
                            let before = cs.settings_state.clone();
                            if adjust_setting(&mut cs.settings_state, field, step) {
                                let msg = change_message(&cs.settings_state, field);
                                cs.notify(msg);
                                let req = save_request(&cs.settings_state, field);
                                let cava_enabled = cs.settings_state.cava_enabled;
                                change = Some((field, before, req, cava_enabled));
                            }
                        }
                        SettingsRow::Field(_) => {}
                    }
                }
                _ => {}
            }
        }

        let Some((change, before, req, cava_enabled)) = change else {
            return Ok(());
        };

        if let Err(e) = self.client.request(req).await {
            let mut cs = self.client_state.write().await;
            restore_field(&mut cs.settings_state, &before, change);
            cs.notify_error(format!("Not saved: {e}"));
            return Ok(());
        }

        // Cava lifecycle is client-side; daemon toggle doesn't affect it.
        let cava_running = self.cava_parser.is_some();
        match change {
            SettingsField::Cava if !cava_enabled => {
                if cava_running {
                    self.stop_cava();
                    self.client_state.write().await.cava_screen.clear();
                }
            }
            SettingsField::Theme => {
                if cava_enabled {
                    self.restart_cava().await;
                }
            }
            field if field.needs_cava() && cava_enabled => {
                if field == SettingsField::Cava {
                    // Switching the visualiser on gives a refused config another try.
                    self.cava_refused = None;
                }
                self.restart_cava().await;
            }
            _ => {}
        }

        Ok(())
    }
}

/// The request that saves `field` as it is now in `s`.
fn save_request(s: &SettingsState, field: SettingsField) -> DaemonRequest {
    match field {
        SettingsField::Theme => DaemonRequest::SetTheme(s.theme_name().to_string()),
        SettingsField::Cava => DaemonRequest::SetCavaEnabled(s.cava_enabled),
        SettingsField::CavaSize => DaemonRequest::SetCavaSize(s.cava_size),
        SettingsField::CavaAxes | SettingsField::CavaColors | SettingsField::CavaOption(_) => {
            DaemonRequest::SetCavaView(s.cava_view)
        }
        SettingsField::CoverArt => DaemonRequest::SetCoverArtEnabled(s.cover_art),
        SettingsField::CoverArtSize => DaemonRequest::SetCoverArtSize(s.cover_art_size),
        SettingsField::Repeat => DaemonRequest::SetRepeatMode(s.repeat_mode),
        SettingsField::AutoContinue => DaemonRequest::SetAutoContinue(s.auto_continue),
        SettingsField::Scrobble => DaemonRequest::SetScrobble(s.scrobble),
        SettingsField::ReplayGain | SettingsField::ReplayGainPreamp => {
            DaemonRequest::SetReplayGain {
                mode: s.replay_gain,
                preamp_db: s.replay_gain_preamp,
            }
        }
        SettingsField::Daemon => DaemonRequest::SetDaemonEnabled(s.daemon_enabled),
        SettingsField::Notifications => DaemonRequest::SetNotifications(s.notifications),
        SettingsField::QueueFilter => DaemonRequest::SetQueueFilterEnabled(s.queue_filter),
    }
}

/// Put back the one setting whose save failed; the rest may have changed since.
fn restore_field(s: &mut SettingsState, before: &SettingsState, field: SettingsField) {
    match field {
        SettingsField::Theme => s.theme_index = before.theme_index.min(s.themes.len() - 1),
        SettingsField::Cava => s.cava_enabled = before.cava_enabled,
        SettingsField::CavaSize => s.cava_size = before.cava_size,
        SettingsField::CavaAxes | SettingsField::CavaColors | SettingsField::CavaOption(_) => {
            s.cava_view = before.cava_view;
        }
        SettingsField::CoverArt => s.cover_art = before.cover_art,
        SettingsField::CoverArtSize => s.cover_art_size = before.cover_art_size,
        SettingsField::Repeat => s.repeat_mode = before.repeat_mode,
        SettingsField::AutoContinue => s.auto_continue = before.auto_continue,
        SettingsField::Scrobble => s.scrobble = before.scrobble,
        SettingsField::ReplayGain => s.replay_gain = before.replay_gain,
        SettingsField::ReplayGainPreamp => s.replay_gain_preamp = before.replay_gain_preamp,
        SettingsField::Daemon => s.daemon_enabled = before.daemon_enabled,
        SettingsField::Notifications => s.notifications = before.notifications,
        SettingsField::QueueFilter => s.queue_filter = before.queue_filter,
    }
}

/// `step`: -1 for left, +1 for right/enter. Returns whether `field` changed,
/// so the caller can dispatch + notify.
fn adjust_setting(s: &mut SettingsState, field: SettingsField, step: i32) -> bool {
    use crate::config::RepeatMode;
    match field {
        SettingsField::Theme => {
            if step < 0 {
                s.prev_theme();
            } else {
                s.next_theme();
            }
        }
        SettingsField::Cava => s.cava_enabled = !s.cava_enabled,
        SettingsField::CavaSize => {
            let cur = i32::from(s.cava_size);
            let new = crate::num::u8_sat((cur + step * 5).clamp(10, 80));
            return std::mem::replace(&mut s.cava_size, new) != new;
        }
        SettingsField::CavaAxes => s.cava_view.axes = !s.cava_view.axes,
        SettingsField::CavaColors => s.cava_view.colors = s.cava_view.colors.cycle(step),
        SettingsField::CavaOption(opt) => {
            if s.cava_axes_own(opt) {
                return false;
            }
            let shown = s.cava_plan().get(opt);
            s.cava_view.step(opt, shown, step);
        }
        SettingsField::CoverArt => s.cover_art = !s.cover_art,
        SettingsField::CoverArtSize => {
            let cur = i32::from(s.cover_art_size);
            let new = crate::num::u8_sat((cur + step * 2).clamp(8, 24));
            return std::mem::replace(&mut s.cover_art_size, new) != new;
        }
        // Left and right both cycle; left goes one back, right one forward.
        SettingsField::Repeat => {
            s.repeat_mode = if step < 0 {
                match s.repeat_mode {
                    RepeatMode::Off => RepeatMode::All,
                    RepeatMode::One => RepeatMode::Off,
                    RepeatMode::All => RepeatMode::One,
                }
            } else {
                s.repeat_mode.cycle()
            };
        }
        SettingsField::AutoContinue => s.auto_continue = !s.auto_continue,
        SettingsField::Scrobble => s.scrobble = !s.scrobble,
        SettingsField::ReplayGain => {
            s.replay_gain = if step < 0 {
                s.replay_gain.cycle_back()
            } else {
                s.replay_gain.cycle()
            };
        }
        SettingsField::ReplayGainPreamp => {
            let new = crate::config::clamp_replay_gain_preamp(
                s.replay_gain_preamp
                    .saturating_add(i8::try_from(step).unwrap_or(0)),
            );
            return std::mem::replace(&mut s.replay_gain_preamp, new) != new;
        }
        SettingsField::QueueFilter => s.queue_filter = !s.queue_filter,
        SettingsField::Daemon => s.daemon_enabled = !s.daemon_enabled,
        SettingsField::Notifications => s.notifications = !s.notifications,
    }
    true
}

fn change_message(s: &SettingsState, change: SettingsField) -> String {
    match change {
        SettingsField::Theme => format!("Theme: {}", s.theme_name()),
        SettingsField::Cava => format!("Cava: {}", on_off(s.cava_enabled)),
        SettingsField::CavaSize => format!("Cava Size: {}%", s.cava_size),
        SettingsField::CavaColors => format!("Cava Colors: {}", s.cava_colors_text()),
        SettingsField::CavaOption(opt) => {
            format!("{}: {}", change.label(), s.cava_option_text(opt))
        }
        SettingsField::CavaAxes => format!("Cava Axes: {}", on_off(s.cava_view.axes)),
        SettingsField::CoverArt => format!("Cover Art: {}", on_off(s.cover_art)),
        SettingsField::CoverArtSize => format!("Cover Art Size: {} rows", s.cover_art_size),
        SettingsField::Repeat => format!("Repeat: {}", s.repeat_mode.label()),
        SettingsField::AutoContinue => format!("Auto-continue: {}", on_off(s.auto_continue)),
        SettingsField::Scrobble => format!("Scrobble: {}", on_off(s.scrobble)),
        SettingsField::ReplayGain => format!("ReplayGain: {}", s.replay_gain.label()),
        SettingsField::ReplayGainPreamp => {
            format!("ReplayGain Preamp: {:+} dB", s.replay_gain_preamp)
        }
        SettingsField::Daemon => format!("Daemon: {} (restart to apply)", on_off(s.daemon_enabled)),
        SettingsField::Notifications => format!("Notifications: {}", on_off(s.notifications)),
        SettingsField::QueueFilter => format!("Queue filter: {}", on_off(s.queue_filter)),
    }
}

const fn on_off(v: bool) -> &'static str {
    if v {
        "On"
    } else {
        "Off"
    }
}
