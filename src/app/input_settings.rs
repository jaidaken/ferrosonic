use crossterm::event::{self};

use crate::error::Error;

use super::keys::Action;
use super::paging;
use super::{App, AppState, DaemonRequest, Page};

#[derive(Clone, Copy)]
enum SettingChange {
    Theme,
    Cava,
    CavaSize,
    CavaBands,
    CavaLowFreq,
    CavaHighFreq,
    CavaAxes,
    CoverArt,
    CoverArtSize,
    Repeat,
    AutoContinue,
    Scrobble,
    ReplayGain,
    ReplayGainPreamp,
    Daemon,
    Notifications,
    QueueFilter,
}

const SETTINGS_FIELD_COUNT: usize = 17;

impl App {
    // Cohesive single match/render; splitting would fragment one logical unit.
    #[allow(clippy::too_many_lines)]
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub(super) async fn handle_settings_key(&mut self, key: event::KeyEvent) -> Result<(), Error> {
        let mut change: Option<SettingChange> = None;

        {
            let _ds = self.daemon_state.read().await;
            let mut cs = self.client_state.write().await;
            let field = cs.settings_state.selected_field;
            let cava_ok = cs.cava_available;

            let act = cs.keymap.page_action(Page::Settings, &key);
            if let Some(jump) = act.and_then(Action::jump) {
                let height = paging::pane_rows(cs.layout.content);
                cs.settings_state.selected_field =
                    paging::jump_index(Some(field), SETTINGS_FIELD_COUNT, height, jump)
                        .unwrap_or(field);
            }

            match act {
                Some(Action::Up) if field > 0 => {
                    cs.settings_state.selected_field = field - 1;
                }
                Some(Action::Down) if field < SETTINGS_FIELD_COUNT - 1 => {
                    cs.settings_state.selected_field = field + 1;
                }
                Some(Action::SettingDecrease) => {
                    change = adjust_setting(&mut cs.settings_state, field, -1, cava_ok);
                    if let Some(c) = change {
                        let msg = change_message(&cs.settings_state, c);
                        cs.notify(msg);
                    }
                }
                Some(Action::SettingIncrease) => {
                    change = adjust_setting(&mut cs.settings_state, field, 1, cava_ok);
                    if let Some(c) = change {
                        let msg = change_message(&cs.settings_state, c);
                        cs.notify(msg);
                    }
                }
                _ => {}
            }
        }

        let Some(change) = change else {
            return Ok(());
        };

        let (
            theme_name,
            cava_enabled,
            cava_size,
            cava_view,
            cover_art,
            cover_art_size,
            repeat_mode,
            auto_continue,
            scrobble,
            replay_gain,
            replay_gain_preamp,
            daemon_enabled,
            notifications,
            queue_filter,
            gradient,
            h_gradient,
        ) = {
            let ds = self.daemon_state.read().await;
            let mut cs = self.client_state.write().await;
            let state = AppState {
                daemon: &ds,
                client: &mut cs,
            };
            let s = &state.client.settings_state;
            (
                s.theme_name().to_string(),
                s.cava_enabled,
                s.cava_size,
                s.cava_view,
                s.cover_art,
                s.cover_art_size,
                s.repeat_mode,
                s.auto_continue,
                s.scrobble,
                s.replay_gain,
                s.replay_gain_preamp,
                s.daemon_enabled,
                s.notifications,
                s.queue_filter,
                s.current_theme().cava_gradient.clone(),
                s.current_theme().cava_horizontal_gradient.clone(),
            )
        };
        let req = match change {
            SettingChange::Theme => DaemonRequest::SetTheme(theme_name),
            SettingChange::Cava => DaemonRequest::SetCavaEnabled(cava_enabled),
            SettingChange::CavaSize => DaemonRequest::SetCavaSize(cava_size),
            SettingChange::CavaBands
            | SettingChange::CavaLowFreq
            | SettingChange::CavaHighFreq
            | SettingChange::CavaAxes => DaemonRequest::SetCavaView(cava_view),
            SettingChange::CoverArt => DaemonRequest::SetCoverArtEnabled(cover_art),
            SettingChange::CoverArtSize => DaemonRequest::SetCoverArtSize(cover_art_size),
            SettingChange::Repeat => DaemonRequest::SetRepeatMode(repeat_mode),
            SettingChange::AutoContinue => DaemonRequest::SetAutoContinue(auto_continue),
            SettingChange::Scrobble => DaemonRequest::SetScrobble(scrobble),
            SettingChange::ReplayGain | SettingChange::ReplayGainPreamp => {
                DaemonRequest::SetReplayGain {
                    mode: replay_gain,
                    preamp_db: replay_gain_preamp,
                }
            }
            SettingChange::Daemon => DaemonRequest::SetDaemonEnabled(daemon_enabled),
            SettingChange::Notifications => DaemonRequest::SetNotifications(notifications),
            SettingChange::QueueFilter => DaemonRequest::SetQueueFilterEnabled(queue_filter),
        };
        if let Err(e) = self.client.request(req).await {
            let ds = self.daemon_state.read().await;
            let mut cs = self.client_state.write().await;
            let state = AppState {
                daemon: &ds,
                client: &mut cs,
            };
            state.client.notify_error(format!("Failed to save: {e}"));
            return Ok(());
        }

        // Cava lifecycle is client-side; daemon toggle doesn't affect it.
        let cava_running = self.cava_parser.is_some();
        let cava_h = u32::from(cava_size);
        match change {
            SettingChange::Cava => {
                if cava_enabled {
                    self.start_cava(&gradient, &h_gradient, cava_h, cava_view);
                } else if cava_running {
                    self.stop_cava();
                    let ds = self.daemon_state.read().await;
                    let mut cs = self.client_state.write().await;
                    let state = AppState {
                        daemon: &ds,
                        client: &mut cs,
                    };
                    state.client.cava_screen.clear();
                }
            }
            SettingChange::Theme
            | SettingChange::CavaSize
            | SettingChange::CavaBands
            | SettingChange::CavaLowFreq
            | SettingChange::CavaHighFreq
            | SettingChange::CavaAxes => {
                if cava_enabled {
                    self.start_cava(&gradient, &h_gradient, cava_h, cava_view);
                }
            }
            SettingChange::CoverArt
            | SettingChange::CoverArtSize
            | SettingChange::Repeat
            | SettingChange::AutoContinue
            | SettingChange::Scrobble
            | SettingChange::ReplayGain
            | SettingChange::ReplayGainPreamp
            | SettingChange::Daemon
            | SettingChange::Notifications
            | SettingChange::QueueFilter => {}
        }

        Ok(())
    }
}

/// `step`: -1 for left, +1 for right/enter. Mutates the settings
/// state and returns the matching `SettingChange` so the caller can
/// dispatch + notify.
fn adjust_setting(
    s: &mut crate::app::state::SettingsState,
    field: usize,
    step: i32,
    cava_ok: bool,
) -> Option<SettingChange> {
    use crate::config::RepeatMode;
    match field {
        0 => {
            if step < 0 {
                s.prev_theme();
            } else {
                s.next_theme();
            }
            Some(SettingChange::Theme)
        }
        1 if cava_ok => {
            s.cava_enabled = !s.cava_enabled;
            Some(SettingChange::Cava)
        }
        2 if cava_ok => {
            let cur = i32::from(s.cava_size);
            let new = crate::num::u8_sat((cur + step * 5).clamp(10, 80));
            if new == s.cava_size {
                None
            } else {
                s.cava_size = new;
                Some(SettingChange::CavaSize)
            }
        }
        3..=6 if cava_ok => adjust_cava_view(s, field, step),
        7 => {
            s.cover_art = !s.cover_art;
            Some(SettingChange::CoverArt)
        }
        8 => {
            let cur = i32::from(s.cover_art_size);
            let new = crate::num::u8_sat((cur + step * 2).clamp(8, 24));
            if new == s.cover_art_size {
                None
            } else {
                s.cover_art_size = new;
                Some(SettingChange::CoverArtSize)
            }
        }
        9 => {
            // Left and right both cycle; left goes one back, right one forward.
            s.repeat_mode = if step < 0 {
                match s.repeat_mode {
                    RepeatMode::Off => RepeatMode::All,
                    RepeatMode::One => RepeatMode::Off,
                    RepeatMode::All => RepeatMode::One,
                }
            } else {
                s.repeat_mode.cycle()
            };
            Some(SettingChange::Repeat)
        }
        10 => {
            s.auto_continue = !s.auto_continue;
            Some(SettingChange::AutoContinue)
        }
        11 => {
            s.scrobble = !s.scrobble;
            Some(SettingChange::Scrobble)
        }
        12 => {
            s.replay_gain = if step < 0 {
                s.replay_gain.cycle_back()
            } else {
                s.replay_gain.cycle()
            };
            Some(SettingChange::ReplayGain)
        }
        13 => {
            let new = crate::config::clamp_replay_gain_preamp(
                s.replay_gain_preamp
                    .saturating_add(i8::try_from(step).unwrap_or(0)),
            );
            if new == s.replay_gain_preamp {
                None
            } else {
                s.replay_gain_preamp = new;
                Some(SettingChange::ReplayGainPreamp)
            }
        }
        14 => {
            s.queue_filter = !s.queue_filter;
            Some(SettingChange::QueueFilter)
        }
        15 => {
            s.daemon_enabled = !s.daemon_enabled;
            Some(SettingChange::Daemon)
        }
        16 => {
            s.notifications = !s.notifications;
            Some(SettingChange::Notifications)
        }
        _ => None,
    }
}

fn adjust_cava_view(
    s: &mut crate::app::state::SettingsState,
    field: usize,
    step: i32,
) -> Option<SettingChange> {
    let view = &mut s.cava_view;
    match field {
        3 => {
            let new = view.step_bands(step);
            (new != view.bands).then(|| {
                view.bands = new;
                SettingChange::CavaBands
            })
        }
        4 => {
            let new = view.step_low(step);
            (new != view.low_hz).then(|| {
                view.low_hz = new;
                SettingChange::CavaLowFreq
            })
        }
        5 => {
            let new = view.step_high(step);
            (new != view.high_hz).then(|| {
                view.high_hz = new;
                SettingChange::CavaHighFreq
            })
        }
        _ => {
            view.axes = !view.axes;
            Some(SettingChange::CavaAxes)
        }
    }
}

fn change_message(s: &crate::app::state::SettingsState, change: SettingChange) -> String {
    match change {
        SettingChange::Theme => format!("Theme: {}", s.theme_name()),
        SettingChange::Cava => format!("Cava: {}", on_off(s.cava_enabled)),
        SettingChange::CavaSize => format!("Cava Size: {}%", s.cava_size),
        SettingChange::CavaBands => format!("Cava Bands: {}", s.cava_view.bands_text()),
        SettingChange::CavaLowFreq => format!("Cava Low Freq: {} Hz", s.cava_view.low_hz),
        SettingChange::CavaHighFreq => format!("Cava High Freq: {} Hz", s.cava_view.high_hz),
        SettingChange::CavaAxes => format!("Cava Axes: {}", on_off(s.cava_view.axes)),
        SettingChange::CoverArt => format!("Cover Art: {}", on_off(s.cover_art)),
        SettingChange::CoverArtSize => format!("Cover Art Size: {} rows", s.cover_art_size),
        SettingChange::Repeat => format!("Repeat: {}", s.repeat_mode.label()),
        SettingChange::AutoContinue => format!("Auto-continue: {}", on_off(s.auto_continue)),
        SettingChange::Scrobble => format!("Scrobble: {}", on_off(s.scrobble)),
        SettingChange::ReplayGain => format!("ReplayGain: {}", s.replay_gain.label()),
        SettingChange::ReplayGainPreamp => {
            format!("ReplayGain Preamp: {:+} dB", s.replay_gain_preamp)
        }
        SettingChange::Daemon => format!("Daemon: {} (restart to apply)", on_off(s.daemon_enabled)),
        SettingChange::Notifications => format!("Notifications: {}", on_off(s.notifications)),
        SettingChange::QueueFilter => format!("Queue filter: {}", on_off(s.queue_filter)),
    }
}

const fn on_off(v: bool) -> &'static str {
    if v {
        "On"
    } else {
        "Off"
    }
}
