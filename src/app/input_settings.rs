use crossterm::event;

use crate::error::Error;

use super::keys::Action;
use super::paging;
use super::settings_rows::{SettingsField, SettingsRow};
use super::{App, AppState, DaemonRequest, Page, SettingsState};

/// A setting that changed on screen and is not saved yet.
struct Change {
    field: SettingsField,
    before: SettingsState,
    req: DaemonRequest,
    cava_on: bool,
}

impl App {
    pub(super) async fn handle_settings_key(&mut self, key: event::KeyEvent) -> Result<(), Error> {
        // Read per key press: the file can change while the visualiser is off.
        let cava_user = self.load_cava_user();
        let change = self
            .with_state(|s| {
                if s.client.cava_available {
                    s.client.settings_state.cava_user = cava_user;
                }
                settings_step(s, &key)
            })
            .await;
        let Some(Change {
            field,
            before,
            req,
            cava_on,
        }) = change
        else {
            return Ok(());
        };

        if let Err(e) = self.client.request(req).await {
            self.with_client(|client| {
                restore_field(&mut client.settings_state, &before, field);
                client.notify_error(format!("Not saved: {e}"));
            })
            .await;
            return Ok(());
        }
        self.show_cava_change(field, cava_on).await;
        Ok(())
    }

    /// Cava runs in the client, so the daemon does not apply these changes.
    async fn show_cava_change(&mut self, field: SettingsField, cava_on: bool) {
        if field != SettingsField::Theme && !field.needs_cava() {
            return;
        }
        if cava_on {
            if field == SettingsField::Cava {
                // Switching the visualiser on gives a refused config another try.
                self.cava_refused = None;
                self.restart_cava().await;
            } else {
                self.restart_cava_soon();
            }
        } else {
            self.stop_cava();
            self.client_state.write().await.cava_screen.clear();
        }
    }
}

fn settings_step(state: &mut AppState<'_>, key: &event::KeyEvent) -> Option<Change> {
    let act = state.client.keymap.page_action(Page::Settings, key)?;
    let height = paging::pane_rows(state.client.layout.content);
    let cava_ok = state.client.cava_available;
    let settings = &mut state.client.settings_state;
    let row = settings.selected;
    let rows = settings.rows();
    let at = rows.iter().position(|&r| r == row).unwrap_or(0);

    let to = match act {
        Action::Up | Action::Down => paging::step_index(Some(at), rows.len(), act == Action::Down),
        _ => act
            .jump()
            .and_then(|jump| paging::jump_index(Some(at), rows.len(), height, jump)),
    };
    if let Some(&to) = to.and_then(|i| rows.get(i)) {
        settings.selected = to;
        return None;
    }

    let step = match act {
        Action::SettingDecrease => -1,
        Action::SettingIncrease => 1,
        Action::SettingReset => 0,
        _ => return None,
    };
    match row {
        SettingsRow::Section(_) if step == 0 => None,
        SettingsRow::Section(section) => {
            let open = step > 0 && settings.closed.contains(&section);
            settings.set_open(section, open);
            None
        }
        SettingsRow::Field(field) if cava_ok || !field.needs_cava() => {
            let before = settings.clone();
            let changed = match field {
                _ if step != 0 => adjust_setting(settings, field, step),
                SettingsField::CavaOption(opt) => {
                    settings.cava_view.set(opt, None);
                    settings.cava_view != before.cava_view
                }
                _ => false,
            };
            if !changed {
                return None;
            }
            let message = change_message(settings, field);
            let change = Change {
                field,
                before,
                req: save_request(settings, field),
                cava_on: settings.cava_enabled.is_on(),
            };
            state.client.notify(message);
            Some(change)
        }
        SettingsRow::Field(_) => None,
    }
}

/// The request that saves `field` as it is now in `s`.
fn save_request(s: &SettingsState, field: SettingsField) -> DaemonRequest {
    match field {
        SettingsField::Theme => DaemonRequest::SetTheme(s.theme_name().to_string()),
        SettingsField::Cava => DaemonRequest::SetCavaEnabled(s.cava_enabled.is_on()),
        SettingsField::CavaSize => DaemonRequest::SetCavaSize(s.cava_size),
        SettingsField::CavaAxes | SettingsField::CavaColors | SettingsField::CavaOption(_) => {
            DaemonRequest::SetCavaView(s.cava_view)
        }
        SettingsField::CoverArt => DaemonRequest::SetCoverArtEnabled(s.cover_art.is_on()),
        SettingsField::CoverArtSize => DaemonRequest::SetCoverArtSize(s.cover_art_size),
        SettingsField::Repeat => DaemonRequest::SetRepeatMode(s.repeat_mode),
        SettingsField::AutoContinue => DaemonRequest::SetAutoContinue(s.auto_continue.is_on()),
        SettingsField::Scrobble => DaemonRequest::SetScrobble(s.scrobble.is_on()),
        SettingsField::ReplayGain | SettingsField::ReplayGainPreamp => {
            DaemonRequest::SetReplayGain {
                mode: s.replay_gain,
                preamp_db: s.replay_gain_preamp,
            }
        }
        SettingsField::Daemon => DaemonRequest::SetDaemonEnabled(s.daemon_enabled.is_on()),
        SettingsField::Notifications => DaemonRequest::SetNotifications(s.notifications.is_on()),
        SettingsField::QueueFilter => DaemonRequest::SetQueueFilterEnabled(s.queue_filter.is_on()),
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
            let before = s.cava_view;
            s.cava_view.step(opt, shown, step);
            return s.cava_view != before;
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
        SettingsField::Cava => format!("Cava: {}", on_off(s.cava_enabled.is_on())),
        SettingsField::CavaSize => format!("Cava Size: {}%", s.cava_size),
        SettingsField::CavaColors => format!("Cava Colors: {}", s.cava_colors_text()),
        SettingsField::CavaOption(opt) => {
            format!("{}: {}", change.label(), s.cava_option_text(opt))
        }
        SettingsField::CavaAxes => format!("Cava Axes: {}", on_off(s.cava_view.axes)),
        SettingsField::CoverArt => format!("Cover Art: {}", on_off(s.cover_art.is_on())),
        SettingsField::CoverArtSize => format!("Cover Art Size: {} rows", s.cover_art_size),
        SettingsField::Repeat => format!("Repeat: {}", s.repeat_mode.label()),
        SettingsField::AutoContinue => {
            format!("Auto-continue: {}", on_off(s.auto_continue.is_on()))
        }
        SettingsField::Scrobble => format!("Scrobble: {}", on_off(s.scrobble.is_on())),
        SettingsField::ReplayGain => format!("ReplayGain: {}", s.replay_gain.label()),
        SettingsField::ReplayGainPreamp => {
            format!("ReplayGain Preamp: {:+} dB", s.replay_gain_preamp)
        }
        SettingsField::Daemon => format!(
            "Daemon: {} (restart to apply)",
            on_off(s.daemon_enabled.is_on())
        ),
        SettingsField::Notifications => {
            format!("Notifications: {}", on_off(s.notifications.is_on()))
        }
        SettingsField::QueueFilter => format!("Queue filter: {}", on_off(s.queue_filter.is_on())),
    }
}

const fn on_off(v: bool) -> &'static str {
    if v {
        "On"
    } else {
        "Off"
    }
}
