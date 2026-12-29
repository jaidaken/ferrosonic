use crate::app::page_state::LibraryView;
use crate::error::Error;
use crate::ui::pages::library::{build_tree_items, TreeItem};

use super::input_library::{activate_step, play_album_step, play_pane_step, Load, Step};
use super::mouse::{pane_row, Click};
use super::{App, AppState};

impl App {
    pub(super) async fn handle_library_click(&self, click: Click) -> Result<(), Error> {
        let step = self.with_state(|s| click_step(s, click)).await;
        self.run_library_step(step).await;
        Ok(())
    }
}

/// A click on line `row` of the flat album list.
fn album_click(state: &mut AppState<'_>, row: usize, click: Click) -> Step {
    let a = &mut state.client.artists;
    let row = a.album_scroll_offset + row;
    let Some(album) = a.albums.get(row).cloned() else {
        return Step::Done;
    };
    let again = a.album_selected == Some(row) && click.is_double();
    a.focus = 0;
    a.album_selected = Some(row);
    if again {
        return play_album_step(state, album);
    }
    Step::Load(Load::AlbumPane)
}

fn click_step(state: &mut AppState<'_>, click: Click) -> Step {
    let layout = &state.client.layout;
    let left = layout.content_left.unwrap_or(layout.content);
    let right = layout.content_right.unwrap_or(layout.content);

    if let Some(row) = pane_row(left, click.x, click.y) {
        if state.client.artists.view == LibraryView::AlbumList {
            return album_click(state, row, click);
        }
        let items = build_tree_items(state);
        let row = state.client.artists.tree_scroll_offset + row;
        let Some(item) = items.get(row) else {
            return Step::Done;
        };
        let a = &mut state.client.artists;
        let again = a.selected_index == Some(row) && click.is_double();
        a.focus = 0;
        a.selected_index = Some(row);
        if again {
            return activate_step(state, item);
        }
        if matches!(item, TreeItem::Album { .. }) {
            return Step::Load(Load::TreePane(Some(item.clone()), a.next_pane()));
        }
        return Step::Done;
    }

    if let Some(row) = pane_row(right, click.x, click.y) {
        let a = &mut state.client.artists;
        let row = a.song_scroll_offset + row;
        if row >= a.songs.len() {
            return Step::Done;
        }
        let again = a.selected_song == Some(row) && click.is_double();
        a.focus = 1;
        a.selected_song = Some(row);
        if again {
            return play_pane_step(state, row);
        }
    }
    Step::Done
}
