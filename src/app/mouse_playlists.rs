use crate::error::Error;

use super::input_playlists::{open_step, play_pane_step, Step};
use super::input_songs::Ask;
use super::mouse::{pane_row, Click};
use super::{App, AppState};

impl App {
    pub(super) async fn handle_playlists_click(&self, click: Click) -> Result<(), Error> {
        let step = self.with_state(|s| click_step(s, click)).await;
        self.run_playlists_step(step).await;
        Ok(())
    }
}

fn click_step(state: &mut AppState<'_>, click: Click) -> Step {
    let layout = &state.client.layout;
    let left = layout.content_left.unwrap_or(layout.content);
    let right = layout.content_right.unwrap_or(layout.content);
    let p = &mut state.client.playlists;

    if let Some(row) = pane_row(left, click.x, click.y) {
        let row = p.playlist_scroll_offset + row;
        if row < state.daemon.library.playlists.len() {
            let again = p.selected_playlist == Some(row) && click.is_double();
            p.focus = 0;
            p.selected_playlist = Some(row);
            if again {
                return open_step(state);
            }
        }
    } else if let Some(row) = pane_row(right, click.x, click.y) {
        let row = p.song_scroll_offset + row;
        if row < p.songs.len() {
            let again = p.selected_song == Some(row) && click.is_double();
            p.focus = 1;
            p.selected_song = Some(row);
            if again {
                return play_pane_step(state, row);
            }
        }
    }
    Step::Ask(Ask::Nothing)
}
