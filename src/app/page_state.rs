//! Per-page UI state structs.

use crate::app::models::SongOption;
use crate::app::settings_rows::{SettingsField, SettingsRow, SettingsSection};
use crate::cava_user::CavaUserConfig;
use crate::cava_view::{CavaColors, CavaOption, CavaPlan, CavaView};
use crate::config::Switch;
use crate::secret::Secret;
use crate::subsonic::models::Child;
use crate::ui::theme::{ThemeColors, ThemeData};

/// UI state of the Songs page.
#[derive(Debug, Clone, Default)]
pub struct SongsState {
    /// Song lists live in `daemon.library.starred_songs` / `random_songs`; resolve via `AppState::songs_list()`.
    pub selected_option: Option<SongOption>,
    /// Highlighted song index within the active list.
    pub selected_index: Option<usize>,
    /// Focused pane: 0 = list selector, 1 = songs.
    pub focus: usize,
    /// First visible row of the song list.
    pub scroll_offset: usize,
}

/// UI state of the Library (artist tree) page.
#[derive(Debug, Clone, Default)]
pub struct ArtistsState {
    /// Highlighted row in the artist tree.
    pub selected_index: Option<usize>,
    /// IDs of artists whose album list is expanded.
    pub expanded: std::collections::HashSet<String>,
    /// Songs shown in the right-hand pane.
    pub songs: Vec<Child>,
    /// Highlighted song index in the right-hand pane.
    pub selected_song: Option<usize>,
    /// Current filter text.
    pub filter: String,
    /// Whether the filter input is capturing keystrokes.
    pub filter_active: bool,
    /// Server-side search results replacing the tree while filtering.
    pub search_results: Option<crate::subsonic::models::SearchResult3>,
    /// Bumped on every keystroke; spawned search tasks only commit a reply if the gen still matches, drops stale results.
    pub search_gen: u64,
    /// 0 = tree, 1 = songs.
    pub focus: usize,
    /// First visible row of the artist tree.
    pub tree_scroll_offset: usize,
    /// First visible row of the song pane.
    pub song_scroll_offset: usize,
    /// Left-pane view: artist tree (default) or flat album list.
    pub view: LibraryView,
    /// Sort order for the flat album list.
    pub album_sort: AlbumSort,
    /// Flat album list, pulled from the daemon on first switch to album view.
    pub albums: Vec<crate::subsonic::models::Album>,
    /// Highlighted album in the album-list view.
    pub album_selected: Option<usize>,
    /// First visible row of the album list.
    pub album_scroll_offset: usize,
    /// Counts the changes of the song pane; a load that is not the newest is dropped.
    pub pane_turn: u64,
}

impl ArtistsState {
    /// Start a change of the song pane, and make every load before it stale.
    pub const fn next_pane(&mut self) -> u64 {
        self.pane_turn = self.pane_turn.wrapping_add(1);
        self.pane_turn
    }

    /// Reset the library search back to the pristine artist tree.
    ///
    /// ```
    /// use ferrosonic::app::page_state::ArtistsState;
    /// let mut a = ArtistsState::default();
    /// a.filter = "cure".into();
    /// a.filter_active = true;
    /// a.exit_search();
    /// assert!(a.filter.is_empty() && !a.filter_active);
    /// ```
    pub fn exit_search(&mut self) {
        self.filter_active = false;
        self.filter.clear();
        self.search_results = None;
        self.expanded.clear();
        self.selected_index = Some(0);
    }
}

/// Library left-pane view mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryView {
    /// Artists with expandable albums (default).
    #[default]
    ArtistTree,
    /// Flat list of every album.
    AlbumList,
}

/// Sort order for the flat album list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlbumSort {
    /// Alphabetical by album name.
    #[default]
    Name,
    /// By original release year, oldest first.
    ReleaseDate,
}

impl AlbumSort {
    /// The next sort in the cycle.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Name => Self::ReleaseDate,
            Self::ReleaseDate => Self::Name,
        }
    }

    /// Short label for the pane title.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::ReleaseDate => "Date",
        }
    }
}

/// UI state of the Queue page.
#[derive(Debug, Clone, Default)]
pub struct QueueState {
    /// Highlighted queue entry.
    pub selected: Option<usize>,
    /// First visible row of the queue list.
    pub scroll_offset: usize,
    /// True while the save-as-playlist name box is capturing input.
    pub naming_playlist: bool,
    /// Playlist name being typed in that box.
    pub playlist_name: String,
}

/// UI state of the Playlists page.
#[derive(Debug, Clone, Default)]
pub struct PlaylistsState {
    /// Highlighted playlist index.
    pub selected_playlist: Option<usize>,
    /// Songs of the playlist `loaded`, which need not be the highlighted one.
    pub songs: Vec<Child>,
    /// ID of the playlist that `songs` came from; song edits go to this one.
    pub loaded: Option<String>,
    /// Counts the playlists opened; a load that is not the newest is dropped.
    pub open_turn: u64,
    /// True while the server saves a change to `songs`; the next change must wait,
    /// because it names a song by its place in the list.
    pub editing: bool,
    /// Highlighted song index in the song pane.
    pub selected_song: Option<usize>,
    /// 0 = playlists, 1 = songs.
    pub focus: usize,
    /// First visible row of the playlist list.
    pub playlist_scroll_offset: usize,
    /// First visible row of the song pane.
    pub song_scroll_offset: usize,
    /// True while the rename box is capturing input.
    pub renaming: bool,
    /// New playlist name being typed in the rename box.
    pub rename_buf: String,
    /// True while the delete-confirmation prompt is showing.
    pub confirming_delete: bool,
}

/// Overlay state for adding a song to a playlist, opened from any song pane.
#[derive(Debug, Clone, Default)]
pub struct PlaylistPicker {
    /// True while the picker overlay is capturing input.
    pub active: bool,
    /// Highlighted playlist index in the picker list.
    pub selected: usize,
    /// The song queued to be added once a playlist is chosen.
    pub song: Option<Child>,
}

/// UI state of the Server (credentials) page.
#[derive(Clone, Default, Debug)]
pub struct ServerState {
    /// 0=URL, 1=Username, 2=Password, 3=Test, 4=Save.
    pub selected_field: usize,
    /// Server base URL being edited.
    pub base_url: String,
    /// Username being edited.
    pub username: String,
    /// Password being edited.
    pub password: Secret,
    /// Status line from the last test or save action.
    pub status: Option<String>,
}

/// UI state of the Settings page.
#[derive(Debug, Clone)]
pub struct SettingsState {
    /// The focused settings row.
    pub selected: SettingsRow,
    /// Sections whose fields are hidden.
    pub closed: Vec<SettingsSection>,
    /// All themes available for selection.
    pub themes: Vec<ThemeData>,
    /// Index of the active theme in `themes`.
    pub theme_index: usize,
    /// Whether the cava visualizer is enabled.
    pub cava_enabled: crate::config::Switch,
    /// Cava visualizer height in rows.
    pub cava_size: u8,
    /// Visualiser settings changed in ferrosonic.
    pub cava_view: CavaView,
    /// The user's own cava config, as read at the last cava start.
    pub cava_user: CavaUserConfig,
    /// Takes effect on next TUI launch.
    pub daemon_enabled: crate::config::Switch,
    /// Auto-continue with random songs when the queue ends. Daemon fetches a fresh batch and keeps playing.
    pub auto_continue: crate::config::Switch,
    /// Repeat mode for the queue. Cycled by `r` globally.
    pub repeat_mode: crate::config::RepeatMode,
    /// Replay gain mode applied by mpv.
    pub replay_gain: crate::config::ReplayGainMode,
    /// Replay gain preamp in dB.
    pub replay_gain_preamp: i8,
    /// Show cover art in the now-playing section.
    pub cover_art: crate::config::Switch,
    /// Total now-playing height (rows) when art is visible.
    pub cover_art_size: u8,
    /// Report plays to the server (scrobble / playbackReport).
    pub scrobble: crate::config::Switch,
    /// Show a desktop notification on track change.
    pub notifications: crate::config::Switch,
    /// Apply the configured queue filter rules to bulk queue adds.
    pub queue_filter: crate::config::Switch,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            selected: SettingsRow::Field(SettingsField::Theme),
            closed: vec![SettingsSection::Visualizer],
            themes: vec![ThemeData::default_theme()],
            theme_index: 0,
            cava_enabled: Switch::Off,
            cava_size: 40,
            cava_view: CavaView::default(),
            cava_user: CavaUserConfig::default(),
            daemon_enabled: Switch::On,
            auto_continue: Switch::Off,
            repeat_mode: crate::config::RepeatMode::Off,
            replay_gain: crate::config::ReplayGainMode::Off,
            replay_gain_preamp: 0,
            cover_art: Switch::Off,
            cover_art_size: 16,
            scrobble: Switch::On,
            notifications: Switch::On,
            queue_filter: Switch::On,
        }
    }
}

impl SettingsState {
    /// The selectable rows on screen, top to bottom.
    #[must_use]
    pub fn rows(&self) -> Vec<SettingsRow> {
        let mut rows = Vec::new();
        for section in SettingsSection::ALL {
            rows.push(SettingsRow::Section(section));
            if !self.closed.contains(&section) {
                rows.extend(section.fields().into_iter().map(SettingsRow::Field));
            }
        }
        rows
    }

    /// Open or close a section.
    pub fn set_open(&mut self, section: SettingsSection, open: bool) {
        self.closed.retain(|&s| s != section);
        if !open {
            self.closed.push(section);
        }
    }

    /// Every visualiser option settled against the user's cava config.
    #[must_use]
    pub fn cava_plan(&self) -> CavaPlan {
        self.cava_view.resolve(&self.cava_user)
    }

    /// True while the axes dictate `opt`, so changing it would have no effect.
    #[must_use]
    pub const fn cava_axes_own(&self, opt: CavaOption) -> bool {
        self.cava_view.axes
            && matches!(
                opt,
                CavaOption::Orientation | CavaOption::Stereo | CavaOption::Reverse
            )
    }

    /// A cava option's value, with its source while ferrosonic does not override it.
    #[must_use]
    pub fn cava_option_text(&self, opt: CavaOption) -> String {
        let value = opt.text(self.cava_plan().get(opt));
        if self.cava_axes_own(opt) {
            format!("{value} (set by Cava Axes)")
        } else if self.cava_view.get(opt).is_some() {
            value
        } else if self.cava_user.get(opt.ini_key()).is_some() {
            format!("{value} (cava config)")
        } else {
            format!("{value} (default)")
        }
    }

    /// The colour source, naming what `Auto` currently picks.
    #[must_use]
    pub fn cava_colors_text(&self) -> &'static str {
        match self.cava_view.colors {
            CavaColors::Auto if self.cava_user.has_colors() => "Auto (cava config)",
            CavaColors::Auto => "Auto (theme)",
            CavaColors::Theme => "Theme",
            CavaColors::Cava => "Cava config",
        }
    }

    /// Name of the active theme.
    #[must_use]
    pub fn theme_name(&self) -> &str {
        &self.themes[self.theme_index].name
    }

    /// Color palette of the active theme.
    #[must_use]
    pub fn theme_colors(&self) -> &ThemeColors {
        &self.themes[self.theme_index].colors
    }

    /// The active theme.
    #[must_use]
    pub fn current_theme(&self) -> &ThemeData {
        &self.themes[self.theme_index]
    }

    /// Advance to the next theme, wrapping at the end.
    pub const fn next_theme(&mut self) {
        self.theme_index = (self.theme_index + 1) % self.themes.len();
    }

    /// Step back to the previous theme, wrapping at the start.
    pub const fn prev_theme(&mut self) {
        self.theme_index = (self.theme_index + self.themes.len() - 1) % self.themes.len();
    }

    /// Returns true if `name` matched. Otherwise falls back to index 0.
    pub fn set_theme_by_name(&mut self, name: &str) -> bool {
        if let Some(idx) = self
            .themes
            .iter()
            .position(|t| t.name.eq_ignore_ascii_case(name))
        {
            self.theme_index = idx;
            true
        } else {
            self.theme_index = 0;
            false
        }
    }
}
