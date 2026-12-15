//! Default key map equals the keys the handlers used before bindings became configurable.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ferrosonic::app::keys::{Action, Keymap, DEFS};
use ferrosonic::app::state::Page;

const NONE: KeyModifiers = KeyModifiers::NONE;

fn ch(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), NONE)
}

fn code(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, NONE)
}

/// (page or None for the global map, key, action): the old hard-coded map, row by row.
fn old_map() -> Vec<(Option<Page>, KeyEvent, Action)> {
    use Action::*;
    let mut rows: Vec<(Option<Page>, KeyEvent, Action)> = vec![
        (None, ch('q'), Quit),
        (None, ch('1'), PageLibrary),
        (None, code(KeyCode::F(1)), PageLibrary),
        (None, ch('2'), PageQueue),
        (None, code(KeyCode::F(2)), PageQueue),
        (None, ch('3'), PageQuickPlay),
        (None, code(KeyCode::F(3)), PageQuickPlay),
        (None, ch('4'), PagePlaylists),
        (None, code(KeyCode::F(4)), PagePlaylists),
        (None, ch('5'), PageServer),
        (None, code(KeyCode::F(5)), PageServer),
        (None, ch('6'), PageSettings),
        (None, code(KeyCode::F(6)), PageSettings),
        (None, ch('p'), Pause),
        (None, ch(' '), Pause),
        (None, ch('-'), VolumeDown),
        (None, ch('+'), VolumeUp),
        (
            None,
            KeyEvent::new(KeyCode::Char('+'), KeyModifiers::SHIFT),
            VolumeUp,
        ),
        (None, ch('='), VolumeUp),
        (None, ch('['), VolumeDown5),
        (None, ch(']'), VolumeUp5),
        (None, ch('l'), Next),
        (None, ch('h'), Prev),
        (None, ch('n'), StarPlaying),
        (None, ch('T'), ShuffleLibrary),
        (
            None,
            KeyEvent::new(KeyCode::Char('T'), KeyModifiers::SHIFT),
            ShuffleLibrary,
        ),
        (None, ch('A'), RandomAlbum),
        (None, ch('r'), Repeat),
        (
            None,
            KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL),
            Refresh,
        ),
    ];
    let lib = Some(Page::Library);
    for (k, a) in [
        (ch('/'), Search),
        (code(KeyCode::Esc), ExitSearch),
        (code(KeyCode::Tab), FocusNext),
        (code(KeyCode::Left), FocusLeft),
        (code(KeyCode::Right), FocusRight),
        (code(KeyCode::Up), Up),
        (ch('k'), Up),
        (code(KeyCode::Down), Down),
        (ch('j'), Down),
        (ch('t'), Shuffle),
        (code(KeyCode::Enter), Activate),
        (code(KeyCode::Backspace), Back),
        (ch('e'), Enqueue),
        (ch('i'), PlayNext),
        (ch('m'), StarSelected),
        (ch('a'), AddToPlaylist),
        (ch('v'), ViewToggle),
        (ch('f'), FolderCycle),
        (ch('s'), Sort),
    ] {
        rows.push((lib, k, a));
    }
    let queue = Some(Page::Queue);
    for (k, a) in [
        (code(KeyCode::Up), Up),
        (ch('k'), Up),
        (code(KeyCode::Down), Down),
        (ch('j'), Down),
        (code(KeyCode::Enter), Activate),
        (ch('d'), Remove),
        (ch('J'), MoveDown),
        (ch('K'), MoveUp),
        (ch('t'), Shuffle),
        (ch('s'), SavePlaylist),
        (ch('c'), ClearHistory),
        (ch('m'), StarSelected),
        (ch('a'), AddToPlaylist),
    ] {
        rows.push((queue, k, a));
    }
    let songs = Some(Page::QuickPlay);
    for (k, a) in [
        (code(KeyCode::Up), Up),
        (ch('k'), Up),
        (code(KeyCode::Down), Down),
        (ch('j'), Down),
        (code(KeyCode::Enter), Activate),
        (code(KeyCode::Tab), FocusNext),
        (code(KeyCode::Left), FocusLeft),
        (code(KeyCode::Right), FocusRight),
        (ch('m'), StarSelected),
        (ch('a'), AddToPlaylist),
    ] {
        rows.push((songs, k, a));
    }
    let lists = Some(Page::Playlists);
    for (k, a) in [
        (code(KeyCode::Tab), FocusNext),
        (code(KeyCode::Left), FocusLeft),
        (code(KeyCode::Right), FocusRight),
        (code(KeyCode::Up), Up),
        (ch('k'), Up),
        (code(KeyCode::Down), Down),
        (ch('j'), Down),
        (code(KeyCode::Enter), Activate),
        (ch('e'), Enqueue),
        (ch('i'), PlayNext),
        (ch('t'), Shuffle),
        (ch('m'), StarSelected),
        (ch('R'), RenamePlaylist),
        (ch('D'), DeletePlaylist),
        (ch('d'), Remove),
        (ch('J'), MoveDown),
        (ch('K'), MoveUp),
        (ch('a'), AddToPlaylist),
    ] {
        rows.push((lists, k, a));
    }
    let server = Some(Page::Server);
    for (k, a) in [
        (code(KeyCode::Up), ServerPrevField),
        (code(KeyCode::Down), ServerNextField),
        (code(KeyCode::Tab), FocusNext),
        (code(KeyCode::Enter), Activate),
    ] {
        rows.push((server, k, a));
    }
    let settings = Some(Page::Settings);
    for (k, a) in [
        (code(KeyCode::Up), Up),
        (ch('k'), Up),
        (code(KeyCode::Down), Down),
        (ch('j'), Down),
        (code(KeyCode::Left), SettingDecrease),
        (code(KeyCode::Right), SettingIncrease),
        (code(KeyCode::Enter), SettingIncrease),
    ] {
        rows.push((settings, k, a));
    }
    for page in [
        Page::Library,
        Page::Queue,
        Page::QuickPlay,
        Page::Playlists,
        Page::Server,
        Page::Settings,
    ] {
        for (k, a) in [
            (KeyCode::PageUp, PageUp),
            (KeyCode::PageDown, PageDown),
            (KeyCode::Home, Home),
            (KeyCode::End, End),
        ] {
            rows.push((Some(page), code(k), a));
        }
    }
    rows
}

#[test]
fn default_map_equals_the_old_hard_coded_keys() {
    let map = Keymap::default();
    for (page, ev, want) in old_map() {
        let got = match page {
            None => map.global_action(&ev),
            Some(p) => map.page_action(p, &ev),
        };
        assert_eq!(got, Some(want), "{page:?} {ev:?}");
    }
}

#[test]
fn every_action_has_a_row_in_the_old_map() {
    let covered: std::collections::HashSet<Action> =
        old_map().into_iter().map(|(_, _, a)| a).collect();
    for d in DEFS {
        assert!(covered.contains(&d.action), "no old-map row for {}", d.name);
    }
}

#[test]
fn every_default_key_of_every_action_is_covered_by_a_row() {
    let map = Keymap::default();
    let rows = old_map();
    for d in DEFS {
        for label in map.labels(d.action) {
            let spec_ok = rows.iter().any(|(_, ev, a)| {
                *a == d.action && ferrosonic::app::keys::KeySpec::from_event(ev).display() == label
            });
            assert!(
                spec_ok,
                "{}: default key {label} has no old-map row",
                d.name
            );
        }
    }
}

#[test]
fn unbound_keys_find_nothing() {
    let map = Keymap::default();
    for ev in [
        ch('z'),
        ch('x'),
        KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL),
    ] {
        assert_eq!(map.global_action(&ev), None, "{ev:?}");
        assert_eq!(map.page_action(Page::Library, &ev), None, "{ev:?}");
    }
}

#[test]
fn settings_h_l_space_stay_global() {
    let map = Keymap::default();
    for (c, a) in [
        ('h', Action::Prev),
        ('l', Action::Next),
        (' ', Action::Pause),
    ] {
        assert_eq!(map.global_action(&ch(c)), Some(a));
        assert_eq!(map.page_action(Page::Settings, &ch(c)), None);
    }
}
