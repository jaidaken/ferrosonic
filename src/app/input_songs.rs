use crossterm::event;

use crate::app::models::SongOption;
use crate::error::Error;

use super::keys::Action;
use super::paging;
use super::{App, AppState, DaemonRequest, EnqueueMode, Page};

/// The Quick Play lists, in display order.
const OPTIONS: [SongOption; 3] = [SongOption::Starred, SongOption::Random, SongOption::Radio];

/// What a Quick Play key or click asks of the daemon.
pub(super) enum Ask {
    Nothing,
    /// The daemon answers at once.
    Now(DaemonRequest),
    /// The daemon asks the music server first.
    Slow(DaemonRequest),
}

impl App {
    pub(super) async fn handle_songs_key(&self, key: event::KeyEvent) -> Result<(), Error> {
        let ask = self.with_state(|s| songs_step(s, &key)).await;
        self.run_ask(ask).await;
        Ok(())
    }

    pub(super) async fn run_ask(&self, ask: Ask) {
        match ask {
            Ask::Nothing => {}
            Ask::Now(req) => {
                self.send(req).await;
            }
            Ask::Slow(req) => self.send_slow(req).await,
        }
    }
}

/// Show another Quick Play list, and refresh it.
pub(super) const fn select_option(state: &mut AppState<'_>, option: SongOption) -> Ask {
    let songs = &mut state.client.songs;
    let request = option.refresh_request();
    songs.selected_option = Some(option);
    // The new list has its own length; a carried-over index or scroll points off the end.
    songs.selected_index = None;
    songs.scroll_offset = 0;
    Ask::Slow(request)
}

/// Play the shown list from row `at`.
pub(super) fn play_list(state: &mut AppState<'_>, at: usize) -> Ask {
    let songs = state.songs_list().to_vec();
    Ask::Now(state.play(songs, EnqueueMode::PlayPicked(at)))
}

fn songs_step(state: &mut AppState<'_>, key: &event::KeyEvent) -> Ask {
    let Some(act) = state.client.keymap.page_action(Page::QuickPlay, key) else {
        return Ask::Nothing;
    };
    let len = state.songs_list().len();
    let layout = &state.client.layout;
    let height = paging::pane_rows(layout.content_right.unwrap_or(layout.content));
    let songs = &mut state.client.songs;
    let in_list = songs.focus == 1;
    let option = songs.selected_option.as_ref();

    if let Some(jump) = act.jump() {
        if in_list {
            songs.selected_index = paging::jump_index(songs.selected_index, len, height, jump);
            return Ask::Nothing;
        }
        let cur = option.map_or(0, SongOption::index);
        let to = paging::jump_index(Some(cur), OPTIONS.len(), OPTIONS.len(), jump)
            .filter(|&i| i != cur)
            .and_then(|i| OPTIONS.get(i));
        return to.map_or(Ask::Nothing, |o| select_option(state, o.clone()));
    }

    match act {
        Action::Up | Action::Down if in_list => {
            let down = act == Action::Down;
            songs.selected_index = paging::step_index(songs.selected_index, len, down);
        }
        Action::Up | Action::Down => {
            let to = if act == Action::Down {
                option.and_then(SongOption::next)
            } else {
                option.and_then(SongOption::prev)
            };
            return to.map_or(Ask::Nothing, |o| select_option(state, o));
        }
        Action::Activate => {
            let at = songs.selected_index.filter(|&i| i < len);
            return at.map_or(Ask::Nothing, |at| play_list(state, at));
        }
        Action::FocusNext => songs.focus = usize::from(!in_list),
        Action::FocusLeft => songs.focus = 0,
        Action::FocusRight if len > 0 => {
            songs.focus = 1;
            songs.selected_index = songs.selected_index.or(Some(0));
        }
        Action::StarSelected => return state.star_request().map_or(Ask::Nothing, Ask::Slow),
        Action::AddToPlaylist => state.offer_playlists(),
        _ => {}
    }
    Ask::Nothing
}
