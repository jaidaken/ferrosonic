//! TUI-only state: page, per-page UI, theme prefs, cava buffer, toasts.

use std::time::Instant;

use crate::app::state::{
    ArtistsState, CavaRow, LayoutAreas, Notification, Page, PlaylistPicker, PlaylistsState,
    QueueState, RatingTarget, ServerState, SettingsState, SongsState,
};

/// Where the daemon core runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backend {
    /// Inside this process; it ends with the TUI.
    #[default]
    InProcess,
    /// In a separate daemon process, which outlives the TUI.
    Daemon,
}

/// All client-local UI state; never leaves the TUI process.
#[derive(Debug, Default)]
pub struct ClientState {
    /// Currently displayed page.
    pub page: Page,
    /// Quick Play page state.
    pub songs: SongsState,
    /// Library page state.
    pub artists: ArtistsState,
    /// Queue page state.
    pub queue_state: QueueState,
    /// Playlists page state.
    pub playlists: PlaylistsState,
    /// Lyrics view for the playing song, openable over any page.
    pub lyrics: crate::app::lyrics::LyricsState,
    /// Add-to-playlist picker overlay, openable from any song pane.
    pub playlist_picker: PlaylistPicker,
    /// Server credentials page state.
    pub server_state: ServerState,
    /// Settings page state.
    pub settings_state: SettingsState,
    /// Active footer notification, if any.
    pub notification: Option<Notification>,
    /// Set to end the main event loop; write it through `request_quit`.
    pub should_quit: bool,
    /// Wakes the event loop when a quit arrives while it waits on terminal input.
    pub quit_wake: std::sync::Arc<tokio::sync::Notify>,
    /// Who plays. Gates the quit-confirm prompt: in-process has no daemon to leave running.
    pub backend: Backend,
    /// True while the quit-confirm prompt (stop the daemon?) is showing.
    pub quit_prompt: bool,
    /// Set after the rating prefix key; the next 0-5 key rates this target.
    pub rating_target: Option<RatingTarget>,
    /// Latest parsed cava frame, one entry per row.
    pub cava_screen: Vec<CavaRow>,
    /// Whether a cava binary was found on PATH.
    pub cava_available: bool,
    /// Screen regions from the last layout pass.
    pub layout: LayoutAreas,
    /// When the volume last changed; the now-playing strip shows the
    /// volume slider instead of the progress bar for a short while after.
    pub volume_adjusted_at: Option<Instant>,
    /// Active key bindings: defaults plus the `[keys]` config table.
    pub keymap: std::sync::Arc<crate::app::keys::Keymap>,
    /// Counts the requests to play something new, so a slow load cannot
    /// replace what the user started after it.
    pub play_turn: u64,
    /// Where and when the last click was, to detect a double click.
    pub last_click: Option<(u16, u16, Instant)>,
}

const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(500);

/// How long the volume slider stays up after the last change.
pub const VOLUME_SLIDER_HOLD: std::time::Duration = std::time::Duration::from_secs(2);

impl ClientState {
    /// Start playing something new, and make every load before it stale.
    pub const fn next_play(&mut self) -> u64 {
        self.play_turn = self.play_turn.wrapping_add(1);
        self.play_turn
    }

    /// Record a click; returns the one before it when that is recent enough for a double click.
    pub fn note_click(&mut self, x: u16, y: u16) -> Option<(u16, u16)> {
        self.last_click
            .replace((x, y, Instant::now()))
            .filter(|(_, _, at)| at.elapsed() < DOUBLE_CLICK)
            .map(|(x, y, _)| (x, y))
    }

    /// End the main event loop, also while it waits on a terminal read that never returns.
    pub fn request_quit(&mut self) {
        self.should_quit = true;
        self.quit_wake.notify_one();
    }

    /// True while the transient volume slider should replace the progress bar.
    #[must_use]
    pub fn volume_slider_visible(&self) -> bool {
        self.volume_adjusted_at
            .is_some_and(|t| t.elapsed() < VOLUME_SLIDER_HOLD)
    }

    /// Show `page` and close the lyrics view that would cover it.
    pub const fn switch_page(&mut self, page: Page) {
        self.page = page;
        self.lyrics.open = false;
    }

    /// Show an informational footer notification.
    pub fn notify(&mut self, message: impl Into<String>) {
        self.notification = Some(Notification {
            message: message.into(),
            is_error: false,
            created_at: Instant::now(),
        });
    }

    /// Open the add-to-playlist picker for `song`, selecting the first playlist.
    pub fn open_playlist_picker(&mut self, song: crate::subsonic::models::Child) {
        self.playlist_picker.active = true;
        self.playlist_picker.selected = 0;
        self.playlist_picker.song = Some(song);
    }

    /// Show an error-styled footer notification.
    pub fn notify_error(&mut self, message: impl Into<String>) {
        self.notification = Some(Notification {
            message: message.into(),
            is_error: true,
            created_at: Instant::now(),
        });
    }

    /// Called every tick; clears notifications older than 2s.
    pub fn check_notification_timeout(&mut self) {
        if let Some(ref notif) = self.notification {
            if notif.created_at.elapsed().as_secs() >= 2 {
                self.notification = None;
            }
        }
    }

    /// Dismiss the current notification immediately.
    pub fn clear_notification(&mut self) {
        self.notification = None;
    }
}
