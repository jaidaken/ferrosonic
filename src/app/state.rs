//! Shared application state.

use std::sync::Arc;
use std::time::Instant;
use tokio::sync::RwLock;

use ratatui::layout::Rect;

use crate::app::models::SongOption;
use crate::config::Config;
use crate::subsonic::models::Child;

pub use crate::app::page_state::{
    ArtistsState, PlaylistPicker, PlaylistsState, QueueState, ServerState, SettingsState,
    SongsState,
};

/// Which song the next digit key rates, after the rating prefix key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RatingTarget {
    /// The song under the cursor.
    Selected,
    /// The song now playing.
    Playing,
}

/// Top-level TUI page selected via the header tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// Artist tree with albums and songs.
    #[default]
    Library,
    /// Current play queue.
    Queue,
    /// Starred and random song lists.
    QuickPlay,
    /// Server-side playlists.
    Playlists,
    /// Server credentials editor.
    Server,
    /// Theme, cava, and playback settings.
    Settings,
}

impl Page {
    /// Zero-based tab position in the header.
    #[must_use]
    pub const fn index(&self) -> usize {
        match self {
            Self::Library => 0,
            Self::Queue => 1,
            Self::QuickPlay => 2,
            Self::Playlists => 3,
            Self::Server => 4,
            Self::Settings => 5,
        }
    }

    /// Tab caption shown in the header.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Queue => "Queue",
            Self::QuickPlay => "Quick Play",
            Self::Playlists => "Playlists",
            Self::Server => "Server",
            Self::Settings => "Settings",
        }
    }

    /// Function key bound to this page.
    #[must_use]
    pub const fn shortcut(&self) -> &'static str {
        match self {
            Self::Library => "F1",
            Self::Queue => "F2",
            Self::QuickPlay => "F3",
            Self::Playlists => "F4",
            Self::Server => "F5",
            Self::Settings => "F6",
        }
    }
}

/// Transient footer notification.
#[derive(Debug, Clone)]
pub struct Notification {
    /// Notification text.
    pub message: String,
    /// Whether to style the notification as an error.
    pub is_error: bool,
    /// Creation time, used for expiry.
    pub created_at: Instant,
}

/// Screen regions computed by the layout pass, reused for mouse hit-testing.
#[derive(Debug, Clone, Default)]
pub struct LayoutAreas {
    /// Header bar with tabs and transport buttons.
    pub header: Rect,
    /// Main content region between header and now-playing.
    pub content: Rect,
    /// Now-playing strip at the bottom.
    pub now_playing: Rect,
    /// Left pane of a split content region, when split.
    pub content_left: Option<Rect>,
    /// Right pane of a split content region, when split.
    pub content_right: Option<Rect>,
}

/// Render-pass borrow bundle. `daemon` is shared-read; `client` is exclusive for the scroll-offset + layout-rect writes.
pub struct AppState<'a> {
    /// Daemon state mirror, read-only during render.
    pub daemon: &'a crate::daemon::DaemonState,
    /// Client-local UI state, mutated during render.
    pub client: &'a mut crate::app::client_state::ClientState,
}

/// One rendered row of cava visualizer output.
#[derive(Debug, Clone, Default)]
pub struct CavaRow {
    /// Styled text runs making up the row.
    pub spans: Vec<CavaSpan>,
}

/// One styled text run within a cava row.
#[derive(Debug, Clone)]
pub struct CavaSpan {
    /// Run text.
    pub text: String,
    /// Foreground color.
    pub fg: CavaColor,
    /// Background color.
    pub bg: CavaColor,
}

/// Terminal color parsed from cava's ANSI output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CavaColor {
    /// Terminal default color.
    #[default]
    Default,
    /// 256-color palette index.
    Indexed(u8),
    /// Truecolor RGB value.
    Rgb(u8, u8, u8),
}

impl AppState<'_> {
    /// Song currently loaded in the daemon, if any.
    #[must_use]
    pub fn current_song(&self) -> Option<&Child> {
        self.daemon.current_song()
    }

    /// Song under the cursor on the active page, if the page has one.
    #[must_use]
    pub fn highlighted_song(&self) -> Option<Child> {
        use crate::ui::pages::library::{build_tree_items, TreeItem};
        let c = &*self.client;
        match c.page {
            Page::Queue => c
                .queue_state
                .selected
                .and_then(|i| self.daemon.queue.get(i))
                .cloned(),
            Page::QuickPlay => c
                .songs
                .selected_index
                .and_then(|i| self.songs_list().get(i))
                .cloned(),
            Page::Playlists if c.playlists.focus == 1 => c
                .playlists
                .selected_song
                .and_then(|i| c.playlists.songs.get(i))
                .cloned(),
            Page::Library if c.artists.focus == 1 => c
                .artists
                .selected_song
                .and_then(|i| c.artists.songs.get(i))
                .cloned(),
            Page::Library if c.artists.search_results.is_some() && !c.artists.filter.is_empty() => {
                c.artists
                    .selected_index
                    .and_then(|i| build_tree_items(self).into_iter().nth(i))
                    .and_then(|item| match item {
                        TreeItem::Song { song } => Some(*song),
                        _ => None,
                    })
            }
            _ => None,
        }
    }

    /// Song list backing the Quick Play page's active selection.
    #[must_use]
    pub fn songs_list(&self) -> &[Child] {
        match self.client.songs.selected_option {
            Some(SongOption::Random) => &self.daemon.library.random_songs,
            Some(SongOption::Radio) => &self.daemon.library.radio_stations,
            _ => &self.daemon.library.starred_songs,
        }
    }
}

/// Shared handle to the daemon state mirror.
pub type SharedDaemonState = Arc<RwLock<crate::daemon::DaemonState>>;
/// Shared handle to the client-local UI state.
pub type SharedClientState = Arc<RwLock<crate::app::client_state::ClientState>>;

/// Wrap a fresh `DaemonState` for sharing across tasks.
#[must_use]
pub fn new_shared_daemon_state(config: Config) -> SharedDaemonState {
    Arc::new(RwLock::new(crate::daemon::DaemonState::new(config)))
}

/// Daemon-only constructor: loads the persisted queue snapshot synchronously into the bare `DaemonState` before wrapping in Arc<RwLock>. Tests use `new_shared_daemon_state` to avoid reading the user's real ~/.config/ferrosonic/queue.json.
pub fn new_shared_daemon_state_with_restored_queue(config: Config) -> SharedDaemonState {
    let mut state = crate::daemon::DaemonState::new(config);
    if let Some(snap) = crate::daemon::persistence::QueueSnapshot::load() {
        let count = snap.queue.len();
        let pos = snap.position;
        state.queue = snap.queue;
        state.queue_position = pos;
        tracing::info!("Restored {} queue items (position={:?})", count, pos);
    }
    Arc::new(RwLock::new(state))
}

/// Build the client UI state pre-seeded from the persisted config.
#[must_use]
pub fn new_shared_client_state(config: &Config) -> SharedClientState {
    let mut client = crate::app::client_state::ClientState::default();
    client.server_state.base_url.clone_from(&config.base_url);
    client.server_state.username.clone_from(&config.username);
    client.server_state.password = config.password.clone();
    client.settings_state.cava_enabled = config.cava;
    client.settings_state.cava_size = config.cava_size.clamp(10, 80);
    client.settings_state.cava_view = config.cava_view();
    client.settings_state.daemon_enabled = config.daemon;
    client.settings_state.auto_continue = config.auto_continue;
    client.settings_state.repeat_mode = config.repeat_mode;
    client.settings_state.replay_gain = config.replay_gain;
    client.settings_state.replay_gain_preamp =
        crate::config::clamp_replay_gain_preamp(config.replay_gain_preamp);
    client.settings_state.cover_art = config.cover_art;
    client.settings_state.cover_art_size = config.cover_art_size.clamp(8, 24);
    client.settings_state.scrobble = config.scrobble;
    client.settings_state.notifications = config.notifications;
    client.settings_state.queue_filter = config.queue_filter_enabled;
    client.songs.selected_option = Some(SongOption::Starred);
    let (keymap, warnings) = crate::app::keys::Keymap::from_config(&config.keys);
    for w in warnings {
        tracing::warn!("{w}");
    }
    client.keymap = Arc::new(keymap);
    Arc::new(RwLock::new(client))
}
