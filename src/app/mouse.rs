use crossterm::event::{self, MouseButton, MouseEventKind};
use ratatui::layout::Rect;

use crate::app::models::SongOption;
use crate::app::page_state::LibraryView;
use crate::error::Error;
use crate::ui::header::{Header, HeaderRegion};

use super::input_queue::play_row;
use super::input_songs::{play_list, select_option, Ask};
use super::paging::step_index;
use super::{App, AppState, DaemonRequest, Page};

/// A left click, with the position of the one shortly before it.
#[derive(Clone, Copy)]
pub(super) struct Click {
    pub(super) x: u16,
    pub(super) y: u16,
    before: Option<(u16, u16)>,
}

impl Click {
    pub(super) fn is_double(self) -> bool {
        self.before == Some((self.x, self.y))
    }
}

/// Row of a bordered pane under the pointer; `None` outside the pane.
pub(super) fn pane_row(pane: Rect, x: u16, y: u16) -> Option<usize> {
    let inside = x >= pane.x && x < pane.x + pane.width && y >= pane.y && y < pane.y + pane.height;
    inside.then(|| usize::from(y.saturating_sub(pane.y + 1)))
}

/// Where a click goes after the header and the now-playing strip had their turn.
enum Target {
    Ask(Ask),
    Library,
    Playlists,
}

impl App {
    /// Route one mouse event to header buttons or the active page.
    ///
    /// # Errors
    /// Returns an `Error` if the daemon request fails.
    pub async fn handle_mouse(&mut self, mouse: event::MouseEvent) -> Result<(), Error> {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.handle_mouse_click(mouse.column, mouse.row).await
            }
            MouseEventKind::ScrollUp => {
                self.with_state(|s| scroll(s, false)).await;
                Ok(())
            }
            MouseEventKind::ScrollDown => {
                self.with_state(|s| scroll(s, true)).await;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    async fn handle_mouse_click(&self, x: u16, y: u16) -> Result<(), Error> {
        let (click, target) = self
            .with_state(|s| {
                let before = s.client.note_click(x, y);
                let click = Click { x, y, before };
                (click, click_target(s, click))
            })
            .await;
        match target {
            Target::Ask(ask) => {
                self.run_ask(ask).await;
                Ok(())
            }
            Target::Library => self.handle_library_click(click).await,
            Target::Playlists => self.handle_playlists_click(click).await,
        }
    }
}

const fn within(area: Rect, y: u16) -> bool {
    y >= area.y && y < area.y + area.height
}

fn click_target(state: &mut AppState<'_>, click: Click) -> Target {
    let layout = &state.client.layout;
    if within(layout.header, click.y) {
        let region = Header::region_at(layout.header, click.x, click.y);
        return Target::Ask(region.map_or(Ask::Nothing, |r| header_click(state, r)));
    }
    if within(layout.now_playing, click.y) {
        let duration = state.daemon.now_playing.duration;
        let seek = seek_target(layout.now_playing, click, duration);
        return Target::Ask(seek.map_or(Ask::Nothing, |s| Ask::Now(DaemonRequest::Seek(s))));
    }
    if state.client.lyrics.open || !within(layout.content, click.y) {
        return Target::Ask(Ask::Nothing);
    }
    match state.client.page {
        Page::QuickPlay => Target::Ask(quick_play_click(state, click)),
        Page::Library => Target::Library,
        Page::Queue => Target::Ask(queue_click(state, click)),
        Page::Playlists => Target::Playlists,
        Page::Server | Page::Settings => Target::Ask(Ask::Nothing),
    }
}

const fn header_click(state: &mut AppState<'_>, region: HeaderRegion) -> Ask {
    Ask::Now(match region {
        HeaderRegion::Tab(page) => {
            state.client.switch_page(page);
            return Ask::Nothing;
        }
        HeaderRegion::PrevButton => DaemonRequest::Previous,
        HeaderRegion::PlayButton | HeaderRegion::PauseButton => DaemonRequest::TogglePause,
        // Toolbar Stop clears the queue and stops; MPRIS Stop
        // (DaemonRequest::Stop) keeps the track per spec.
        HeaderRegion::StopButton => {
            state.client.next_play();
            DaemonRequest::ClearQueue
        }
        HeaderRegion::NextButton => DaemonRequest::Next,
    })
}

/// Song position under a click on the progress bar.
fn seek_target(strip: Rect, click: Click, duration: f64) -> Option<f64> {
    const TIME_WIDTH: u16 = 15;
    let inner_width = strip.width.saturating_sub(2);
    let on_bar_line = click.y + 2 == strip.y + strip.height;
    if !on_bar_line || duration <= 0.0 || inner_width <= TIME_WIDTH {
        return None;
    }
    let bar_width = inner_width.saturating_sub(TIME_WIDTH + 2);
    let bar_start = inner_width.saturating_sub(TIME_WIDTH + 2 + bar_width) / 2 + TIME_WIDTH + 2;
    let on_bar = click.x.checked_sub(strip.x + 1 + bar_start)?;
    (on_bar < bar_width).then(|| f64::from(on_bar) / f64::from(bar_width) * duration)
}

fn quick_play_click(state: &mut AppState<'_>, click: Click) -> Ask {
    let layout = &state.client.layout;
    let (Some(left), Some(right)) = (layout.content_left, layout.content_right) else {
        return Ask::Nothing;
    };

    if let Some(row) = pane_row(left, click.x, click.y) {
        let Some(option) = SongOption::from_index(row) else {
            return Ask::Nothing;
        };
        let songs = &mut state.client.songs;
        songs.focus = 0;
        if songs.selected_option.as_ref() == Some(&option) {
            return Ask::Nothing;
        }
        return select_option(state, option);
    }

    let Some(row) = pane_row(right, click.x, click.y) else {
        return Ask::Nothing;
    };
    let row = state.client.songs.scroll_offset + row;
    if row >= state.songs_list().len() {
        return Ask::Nothing;
    }
    let songs = &mut state.client.songs;
    let again = songs.selected_index == Some(row) && click.is_double();
    songs.focus = 1;
    songs.selected_index = Some(row);
    if again {
        return play_list(state, row);
    }
    Ask::Nothing
}

fn queue_click(state: &mut AppState<'_>, click: Click) -> Ask {
    let top = state.client.layout.content.y;
    let q = &mut state.client.queue_state;
    let row = q.scroll_offset + usize::from(click.y.saturating_sub(top + 1));
    if row >= state.daemon.queue.len() {
        return Ask::Nothing;
    }
    // A queue row spans the page, so only the line of the two clicks must match.
    let again = q.selected == Some(row) && click.before.is_some_and(|(_, y)| y == click.y);
    q.selected = Some(row);
    if again {
        return Ask::Now(play_row(state, row));
    }
    Ask::Nothing
}

/// Scroll one row; without a selection, `up` selects nothing where `first_on_up` is false.
const fn scroll_index(
    sel: Option<usize>,
    len: usize,
    down: bool,
    first_on_up: bool,
) -> Option<usize> {
    if sel.is_none() && !down && !first_on_up {
        return None;
    }
    step_index(sel, len, down)
}

fn scroll(state: &mut AppState<'_>, down: bool) {
    if state.client.lyrics.open {
        state.client.lyrics.scroll_by(3, !down);
        return;
    }
    let tree_len = if state.client.page == Page::Library && state.client.artists.focus == 0 {
        crate::ui::pages::library::build_tree_items(state).len()
    } else {
        0
    };
    let listed = state.songs_list().len();
    let client = &mut *state.client;
    match client.page {
        Page::Library => {
            let a = &mut client.artists;
            if a.focus != 0 {
                a.selected_song = scroll_index(a.selected_song, a.songs.len(), down, false);
            } else if a.view == LibraryView::AlbumList {
                a.album_selected = scroll_index(a.album_selected, a.albums.len(), down, false);
            } else {
                a.selected_index = scroll_index(a.selected_index, tree_len, down, false);
            }
        }
        Page::Queue => {
            let q = &mut client.queue_state;
            q.selected = scroll_index(q.selected, state.daemon.queue.len(), down, true);
        }
        Page::QuickPlay if client.songs.focus == 1 => {
            let s = &mut client.songs;
            s.selected_index = scroll_index(s.selected_index, listed, down, true);
        }
        Page::Playlists => {
            let p = &mut client.playlists;
            if p.focus == 0 {
                let len = state.daemon.library.playlists.len();
                p.selected_playlist = scroll_index(p.selected_playlist, len, down, false);
            } else {
                p.selected_song = scroll_index(p.selected_song, p.songs.len(), down, false);
            }
        }
        _ => {}
    }
}
