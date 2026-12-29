//! Configurable key bindings: stable action names, defaults, per-page lookup, `[keys]` overrides.

pub use crate::app::keyspec::KeySpec;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::app::paging::Jump;
use crate::app::state::Page;
use crate::config::{KeyValue, KeysConfig};

const LIST: &[Page] = &[
    Page::Library,
    Page::Queue,
    Page::QuickPlay,
    Page::Playlists,
    Page::Settings,
];
const LIST_V: &[Page] = &[
    Page::Library,
    Page::Queue,
    Page::QuickPlay,
    Page::Playlists,
    Page::Server,
    Page::Settings,
];
const ACT: &[Page] = &[
    Page::Library,
    Page::Queue,
    Page::QuickPlay,
    Page::Playlists,
    Page::Server,
];
const FOCUS_NEXT: &[Page] = &[
    Page::Library,
    Page::QuickPlay,
    Page::Playlists,
    Page::Server,
];
const PANES: &[Page] = &[Page::Library, Page::QuickPlay, Page::Playlists];

const PAGE_NAMES: [&str; 6] = [
    "Library",
    "Queue",
    "Quick Play",
    "Playlists",
    "Server",
    "Settings",
];

/// Every bindable action. The `[keys]` config table names them by [`Action::name`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Quit (asks first when a separate daemon runs).
    Quit,
    /// Show the Library page.
    PageLibrary,
    /// Show the Queue page.
    PageQueue,
    /// Show the Quick Play page.
    PageQuickPlay,
    /// Show the Playlists page.
    PagePlaylists,
    /// Show the Server page.
    PageServer,
    /// Show the Settings page.
    PageSettings,
    /// Toggle play and pause.
    Pause,
    /// Volume down 1 percent.
    VolumeDown,
    /// Volume up 1 percent.
    VolumeUp,
    /// Volume down 5 percent.
    VolumeDown5,
    /// Volume up 5 percent.
    VolumeUp5,
    /// Next track.
    Next,
    /// Previous track.
    Prev,
    /// Star or unstar the playing song.
    StarPlaying,
    /// Replace the queue with a shuffled library and play.
    ShuffleLibrary,
    /// Replace the queue with one random album and play.
    RandomAlbum,
    /// Cycle the repeat mode.
    Repeat,
    /// Reload data from the server.
    Refresh,
    /// Rate the playing song: the next 0-5 key sets the rating.
    RatePlaying,
    /// Rate the highlighted song: the next 0-5 key sets the rating.
    RateSelected,
    /// Open or close the lyrics view.
    Lyrics,
    /// Close the open lyrics view.
    LyricsClose,
    /// Move the selection up.
    Up,
    /// Move the selection down.
    Down,
    /// Move the selection up by the visible height.
    PageUp,
    /// Move the selection down by the visible height.
    PageDown,
    /// Select the first row.
    Home,
    /// Select the last row.
    End,
    /// Play, open or confirm the selected row.
    Activate,
    /// Switch pane (next field on the Server page).
    FocusNext,
    /// Focus the left pane.
    FocusLeft,
    /// Focus the right pane.
    FocusRight,
    /// Return from the song pane to the tree.
    Back,
    /// Start the library search.
    Search,
    /// Clear the library search.
    ExitSearch,
    /// Switch between the artist tree and the album list.
    ViewToggle,
    /// Cycle the active music folder.
    FolderCycle,
    /// Change the album list sort.
    Sort,
    /// Add to the end of the queue.
    Enqueue,
    /// Add after the playing song.
    PlayNext,
    /// Shuffle play or shuffle the queue.
    Shuffle,
    /// Star or unstar the selected song.
    StarSelected,
    /// Add the selected song to a playlist.
    AddToPlaylist,
    /// Remove the selected song.
    Remove,
    /// Move the selected song down.
    MoveDown,
    /// Move the selected song up.
    MoveUp,
    /// Save the queue as a playlist.
    SavePlaylist,
    /// Drop the songs already played.
    ClearHistory,
    /// Rename the selected playlist.
    RenamePlaylist,
    /// Delete the selected playlist.
    DeletePlaylist,
    /// Step the selected setting down.
    SettingDecrease,
    /// Step the selected setting up.
    SettingIncrease,
    /// Drop the selected visualiser override, so the cava config decides again.
    SettingReset,
    /// Select the previous server field.
    ServerPrevField,
    /// Select the next server field.
    ServerNextField,
}

/// One row of the action table: stable name, pages it acts on (empty = every page), default keys.
#[derive(Debug)]
pub struct Def {
    /// The action this row describes.
    pub action: Action,
    /// Stable name used in the `[keys]` config table.
    pub name: &'static str,
    /// Pages where the action is active; empty means global.
    pub pages: &'static [Page],
    /// Default key strings, in display order.
    pub keys: &'static [&'static str],
    /// True for an action that acts only inside an open overlay, a scope of its own.
    pub overlay: bool,
}

const fn d(
    action: Action,
    name: &'static str,
    pages: &'static [Page],
    keys: &'static [&'static str],
) -> Def {
    Def {
        action,
        name,
        pages,
        keys,
        overlay: false,
    }
}

const fn overlay(action: Action, name: &'static str, keys: &'static [&'static str]) -> Def {
    Def {
        action,
        name,
        pages: &[],
        keys,
        overlay: true,
    }
}

/// The action table, in declaration order of [`Action`]. Order decides which action keeps a key that two actions claim.
pub const DEFS: &[Def] = &[
    d(Action::Quit, "quit", &[], &["q"]),
    d(Action::PageLibrary, "page_library", &[], &["1", "f1"]),
    d(Action::PageQueue, "page_queue", &[], &["2", "f2"]),
    d(Action::PageQuickPlay, "page_quickplay", &[], &["3", "f3"]),
    d(Action::PagePlaylists, "page_playlists", &[], &["4", "f4"]),
    d(Action::PageServer, "page_server", &[], &["5", "f5"]),
    d(Action::PageSettings, "page_settings", &[], &["6", "f6"]),
    d(Action::Pause, "pause", &[], &["p", "space"]),
    d(Action::VolumeDown, "volume_down", &[], &["-"]),
    d(Action::VolumeUp, "volume_up", &[], &["+", "="]),
    d(Action::VolumeDown5, "volume_down_5", &[], &["["]),
    d(Action::VolumeUp5, "volume_up_5", &[], &["]"]),
    d(Action::Next, "next", &[], &["l"]),
    d(Action::Prev, "prev", &[], &["h"]),
    d(Action::StarPlaying, "star_playing", &[], &["n"]),
    d(Action::ShuffleLibrary, "shuffle_library", &[], &["shift+t"]),
    d(Action::RandomAlbum, "random_album", &[], &["shift+a"]),
    d(Action::Repeat, "repeat", &[], &["r"]),
    d(Action::Refresh, "refresh", &[], &["ctrl+r"]),
    d(Action::RatePlaying, "rate_playing", &[], &["shift+n"]),
    d(Action::RateSelected, "rate_selected", &[], &["*"]),
    d(Action::Lyrics, "lyrics", &[], &["y"]),
    overlay(Action::LyricsClose, "lyrics_close", &["esc"]),
    d(Action::Up, "up", LIST, &["up", "k"]),
    d(Action::Down, "down", LIST, &["down", "j"]),
    d(Action::PageUp, "page_up", LIST_V, &["pageup"]),
    d(Action::PageDown, "page_down", LIST_V, &["pagedown"]),
    d(Action::Home, "home", LIST_V, &["home"]),
    d(Action::End, "end", LIST_V, &["end"]),
    d(Action::Activate, "activate", ACT, &["enter"]),
    d(Action::FocusNext, "focus_next", FOCUS_NEXT, &["tab"]),
    d(Action::FocusLeft, "focus_left", PANES, &["left"]),
    d(Action::FocusRight, "focus_right", PANES, &["right"]),
    d(Action::Back, "back", &[Page::Library], &["backspace"]),
    d(Action::Search, "search", &[Page::Library], &["/"]),
    d(
        Action::ExitSearch,
        "exit_search",
        &[Page::Library],
        &["esc"],
    ),
    d(Action::ViewToggle, "view_toggle", &[Page::Library], &["v"]),
    d(
        Action::FolderCycle,
        "folder_cycle",
        &[Page::Library],
        &["f"],
    ),
    d(Action::Sort, "sort", &[Page::Library], &["s"]),
    d(
        Action::Enqueue,
        "enqueue",
        &[Page::Library, Page::Playlists],
        &["e"],
    ),
    d(
        Action::PlayNext,
        "play_next",
        &[Page::Library, Page::Playlists],
        &["i"],
    ),
    d(
        Action::Shuffle,
        "shuffle",
        &[Page::Library, Page::Queue, Page::Playlists],
        &["t"],
    ),
    d(
        Action::StarSelected,
        "star_selected",
        &[Page::Library, Page::Queue, Page::QuickPlay, Page::Playlists],
        &["m"],
    ),
    d(
        Action::AddToPlaylist,
        "add_to_playlist",
        &[Page::Library, Page::Queue, Page::QuickPlay, Page::Playlists],
        &["a"],
    ),
    d(
        Action::Remove,
        "remove",
        &[Page::Queue, Page::Playlists],
        &["d"],
    ),
    d(
        Action::MoveDown,
        "move_down",
        &[Page::Queue, Page::Playlists],
        &["shift+j"],
    ),
    d(
        Action::MoveUp,
        "move_up",
        &[Page::Queue, Page::Playlists],
        &["shift+k"],
    ),
    d(
        Action::SavePlaylist,
        "save_playlist",
        &[Page::Queue],
        &["s"],
    ),
    d(
        Action::ClearHistory,
        "clear_history",
        &[Page::Queue],
        &["c"],
    ),
    d(
        Action::RenamePlaylist,
        "rename_playlist",
        &[Page::Playlists],
        &["shift+r"],
    ),
    d(
        Action::DeletePlaylist,
        "delete_playlist",
        &[Page::Playlists],
        &["shift+d"],
    ),
    d(
        Action::SettingDecrease,
        "setting_decrease",
        &[Page::Settings],
        &["left"],
    ),
    d(
        Action::SettingIncrease,
        "setting_increase",
        &[Page::Settings],
        &["right", "enter"],
    ),
    d(
        Action::SettingReset,
        "setting_reset",
        &[Page::Settings],
        &["delete", "backspace"],
    ),
    d(
        Action::ServerPrevField,
        "server_prev_field",
        &[Page::Server],
        &["up"],
    ),
    d(
        Action::ServerNextField,
        "server_next_field",
        &[Page::Server],
        &["down"],
    ),
];

impl Action {
    /// The table row of this action.
    #[must_use]
    pub const fn def(self) -> &'static Def {
        &DEFS[self as usize]
    }

    /// Stable config name.
    ///
    /// ```
    /// use ferrosonic::app::keys::Action;
    /// assert_eq!(Action::Next.name(), "next");
    /// ```
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.def().name
    }

    /// Look an action up by its config name.
    ///
    /// ```
    /// use ferrosonic::app::keys::Action;
    /// assert_eq!(Action::from_name("refresh"), Some(Action::Refresh));
    /// assert_eq!(Action::from_name("nope"), None);
    /// ```
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        DEFS.iter().find(|d| d.name == name).map(|d| d.action)
    }

    /// True for the six actions that switch page.
    #[must_use]
    pub const fn is_page_switch(self) -> bool {
        matches!(
            self,
            Self::PageLibrary
                | Self::PageQueue
                | Self::PageQuickPlay
                | Self::PagePlaylists
                | Self::PageServer
                | Self::PageSettings
        )
    }

    /// The list jump this action performs, if it is one.
    #[must_use]
    pub const fn jump(self) -> Option<Jump> {
        match self {
            Self::PageUp => Some(Jump::PageUp),
            Self::PageDown => Some(Jump::PageDown),
            Self::Home => Some(Jump::Home),
            Self::End => Some(Jump::End),
            _ => None,
        }
    }
}

/// Key bindings in force: one key list per [`Action`].
#[derive(Clone, Debug)]
pub struct Keymap {
    binds: Vec<Vec<KeySpec>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            binds: DEFS.iter().map(default_keys).collect(),
        }
    }
}

fn default_keys(d: &Def) -> Vec<KeySpec> {
    d.keys
        .iter()
        .filter_map(|k| KeySpec::parse(k).ok())
        .collect()
}

fn scopes(d: &Def) -> Vec<usize> {
    if d.overlay {
        vec![PAGE_NAMES.len()]
    } else if d.pages.is_empty() {
        (0..PAGE_NAMES.len()).collect()
    } else {
        d.pages.iter().map(Page::index).collect()
    }
}

/// One accepted key: page index, key, table row.
type Claim = (usize, KeySpec, usize);

fn claim_keys(
    i: usize,
    keys: &[KeySpec],
    claims: &mut Vec<Claim>,
    warnings: &mut Vec<String>,
) -> Vec<KeySpec> {
    let d = &DEFS[i];
    let mine = scopes(d);
    let mut accepted: Vec<KeySpec> = Vec::new();
    for key in keys {
        if accepted.contains(key) {
            continue;
        }
        let clash = claims
            .iter()
            .find(|(s, k, j)| *j != i && k == key && mine.contains(s));
        if let Some(&(scope, _, j)) = clash {
            let other = &DEFS[j];
            let place = if d.pages.is_empty() && other.pages.is_empty() {
                "globally".to_string()
            } else {
                PAGE_NAMES.get(scope).map_or_else(
                    || "in the lyrics view".to_string(),
                    |name| format!("on the {name} page"),
                )
            };
            warnings.push(format!(
                "[keys] \"{}\" is bound to both `{}` and `{}` {place}; `{}` ignored for that key",
                key.display(),
                other.name,
                d.name,
                d.name,
            ));
            continue;
        }
        accepted.push(*key);
    }
    for key in &accepted {
        for s in &mine {
            claims.push((*s, *key, i));
        }
    }
    accepted
}

fn read_override(name: &str, value: &KeyValue, warnings: &mut Vec<String>) -> Option<Vec<KeySpec>> {
    let raw: Vec<&str> = match value {
        KeyValue::One(s) => vec![s.as_str()],
        KeyValue::Many(v) => v.iter().map(String::as_str).collect(),
        KeyValue::Other(_) => {
            warnings.push(format!(
                "[keys] {name}: value must be a key string or a list of key strings; default kept"
            ));
            return None;
        }
    };
    let mut keys: Vec<KeySpec> = Vec::new();
    for s in raw {
        match KeySpec::parse(s) {
            Ok(k) => keys.push(k),
            Err(e) => warnings.push(format!("[keys] {name}: cannot read key \"{s}\": {e}")),
        }
    }
    if keys.is_empty() {
        warnings.push(format!("[keys] {name}: no usable key; default kept"));
        return None;
    }
    Some(keys)
}

impl Keymap {
    /// Build the map from the `[keys]` table. Returns the map and one warning per problem; a bad entry keeps the default.
    ///
    /// ```
    /// use ferrosonic::app::keys::{Action, Keymap};
    /// use ferrosonic::config::{KeyValue, KeysConfig};
    /// let mut cfg = KeysConfig::new();
    /// cfg.insert("next".into(), KeyValue::One("n".into()));
    /// let (map, warnings) = Keymap::from_config(&cfg);
    /// assert_eq!(map.labels(Action::Next), vec!["n".to_string()]);
    /// assert!(!warnings.is_empty());
    /// ```
    #[must_use]
    pub fn from_config(cfg: &KeysConfig) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let mut over: Vec<Option<Vec<KeySpec>>> = vec![None; DEFS.len()];
        for (name, value) in cfg {
            match DEFS.iter().position(|d| d.name == name) {
                Some(i) => over[i] = read_override(name, value, &mut warnings),
                None => warnings.push(format!("[keys] unknown action \"{name}\" ignored")),
            }
        }
        // Overrides claim keys before defaults, so an explicit choice beats a default.
        let order: Vec<usize> = (0..DEFS.len())
            .filter(|&i| over[i].is_some())
            .chain((0..DEFS.len()).filter(|&i| over[i].is_none()))
            .collect();
        let mut claims: Vec<Claim> = Vec::new();
        let mut binds: Vec<Vec<KeySpec>> = vec![Vec::new(); DEFS.len()];
        for i in order {
            let mut accepted = over[i].as_ref().map_or_else(Vec::new, |keys| {
                claim_keys(i, keys, &mut claims, &mut warnings)
            });
            if accepted.is_empty() {
                if over[i].is_some() {
                    warnings.push(format!(
                        "[keys] {}: every key is taken by another action; default kept",
                        DEFS[i].name
                    ));
                }
                accepted = claim_keys(i, &default_keys(&DEFS[i]), &mut claims, &mut warnings);
            }
            binds[i] = accepted;
        }
        (Self { binds }, warnings)
    }

    fn find(&self, ev: &KeyEvent, applies: impl Fn(&Def) -> bool) -> Option<Action> {
        let hit = |spec: KeySpec| {
            DEFS.iter()
                .zip(&self.binds)
                .find(|(d, keys)| applies(d) && keys.contains(&spec))
                .map(|(d, _)| d.action)
        };
        // Function keys act with any modifier held, as in 0.7.1; an exact binding still wins.
        hit(KeySpec::from_event(ev)).or_else(|| match ev.code {
            KeyCode::F(_) if !ev.modifiers.is_empty() => {
                hit(KeySpec::new(ev.code, KeyModifiers::NONE))
            }
            _ => None,
        })
    }

    /// The global action bound to this key, if any.
    #[must_use]
    pub fn global_action(&self, ev: &KeyEvent) -> Option<Action> {
        self.find(ev, |d| d.pages.is_empty() && !d.overlay)
    }

    /// The lyrics action bound to this key. While the view is open the close and scroll keys count too.
    #[must_use]
    pub fn lyrics_action(&self, ev: &KeyEvent, open: bool) -> Option<Action> {
        self.find(ev, |d| {
            d.action == Action::Lyrics
                || (open
                    && (d.overlay
                        || matches!(d.action, Action::Up | Action::Down)
                        || d.action.jump().is_some()))
        })
    }

    /// The action of `page` bound to this key, if any.
    #[must_use]
    pub fn page_action(&self, page: Page, ev: &KeyEvent) -> Option<Action> {
        self.find(ev, |d| d.pages.contains(&page))
    }

    /// Display text of every key bound to `action`.
    #[must_use]
    pub fn labels(&self, action: Action) -> Vec<String> {
        self.binds[action as usize]
            .iter()
            .map(KeySpec::display)
            .collect()
    }

    /// Display text of the first key of each action, joined by `sep`; unbound actions are skipped.
    #[must_use]
    pub fn first_labels(&self, actions: &[Action], sep: &str) -> String {
        let firsts: Vec<String> = actions
            .iter()
            .filter_map(|&a| self.binds[a as usize].first().map(KeySpec::display))
            .collect();
        firsts.join(sep)
    }

    /// Display text of every key of the actions, joined by `sep`, repeats dropped.
    #[must_use]
    pub fn all_labels(&self, actions: &[Action], sep: &str) -> String {
        let mut all: Vec<String> = Vec::new();
        for &a in actions {
            for label in self.labels(a) {
                if !all.contains(&label) {
                    all.push(label);
                }
            }
        }
        all.join(sep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyModifiers};

    fn ev(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    #[test]
    fn table_order_matches_enum_discriminants() {
        for (i, d) in DEFS.iter().enumerate() {
            assert_eq!(d.action as usize, i, "{} out of order", d.name);
        }
    }

    #[test]
    fn action_names_are_unique_snake_case() {
        let mut seen = std::collections::HashSet::new();
        for d in DEFS {
            assert!(seen.insert(d.name), "duplicate name {}", d.name);
            assert!(d
                .name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
        }
    }

    #[test]
    fn every_default_key_string_parses() {
        for d in DEFS {
            assert_eq!(default_keys(d).len(), d.keys.len(), "{}", d.name);
        }
    }

    #[test]
    fn defaults_have_no_conflicts() {
        let (map, warnings) = Keymap::from_config(&KeysConfig::new());
        assert!(warnings.is_empty(), "{warnings:?}");
        for (i, d) in DEFS.iter().enumerate() {
            assert_eq!(map.binds[i], default_keys(d), "{}", d.name);
        }
    }

    #[test]
    fn function_keys_switch_pages_with_any_modifier_unless_bound_exactly() {
        let map = Keymap::default();
        for mods in [
            KeyModifiers::NONE,
            KeyModifiers::SHIFT,
            KeyModifiers::CONTROL,
            KeyModifiers::ALT,
        ] {
            assert_eq!(
                map.global_action(&ev(KeyCode::F(2), mods)),
                Some(Action::PageQueue),
                "{mods:?}"
            );
        }
        let mut cfg = KeysConfig::new();
        cfg.insert("next".into(), KeyValue::One("shift+f2".into()));
        let (map, warnings) = Keymap::from_config(&cfg);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            map.global_action(&ev(KeyCode::F(2), KeyModifiers::SHIFT)),
            Some(Action::Next)
        );
        assert_eq!(
            map.global_action(&ev(KeyCode::F(2), KeyModifiers::CONTROL)),
            Some(Action::PageQueue)
        );
    }

    #[test]
    fn event_matching_ignores_shift_on_chars() {
        let map = Keymap::default();
        assert_eq!(
            map.global_action(&ev(KeyCode::Char('T'), KeyModifiers::SHIFT)),
            Some(Action::ShuffleLibrary)
        );
        assert_eq!(
            map.global_action(&ev(KeyCode::Char('T'), KeyModifiers::NONE)),
            Some(Action::ShuffleLibrary)
        );
        assert_eq!(
            map.global_action(&ev(KeyCode::Char('r'), KeyModifiers::CONTROL)),
            Some(Action::Refresh)
        );
        assert_eq!(
            map.global_action(&ev(KeyCode::Char('r'), KeyModifiers::NONE)),
            Some(Action::Repeat)
        );
    }
}
