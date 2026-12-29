use crossterm::event::{self, KeyCode};
use rand::seq::SliceRandom;

use crate::error::Error;
use crate::ipc::DaemonResponse;
use crate::subsonic::models::Child;

use super::input_songs::Ask;
use super::keys::Action;
use super::paging;
use super::{App, AppState, DaemonRequest, EnqueueMode, Page, PlaylistsState};

/// What a playlist key or click leaves to do once the state locks are free.
pub(super) enum Step {
    Ask(Ask),
    /// Load a playlist into the song pane.
    Open {
        id: String,
        name: String,
        turn: u64,
    },
    /// Save a change to the song pane, which already shows it.
    Edit {
        id: String,
        req: DaemonRequest,
    },
}

const DONE: Step = Step::Ask(Ask::Nothing);

impl App {
    pub(super) async fn handle_playlists_key(&self, key: event::KeyEvent) -> Result<(), Error> {
        let step = self.with_state(|s| playlists_step(s, &key)).await;
        self.run_playlists_step(step).await;
        Ok(())
    }

    pub(super) async fn run_playlists_step(&self, step: Step) {
        match step {
            Step::Ask(ask) => self.run_ask(ask).await,
            Step::Open { id, name, turn } => {
                self.detach(|app| async move { app.open_playlist(id, name, turn).await })
                    .await;
            }
            Step::Edit { id, req } => {
                self.detach(|app| async move { app.save_playlist_edit(id, req).await })
                    .await;
            }
        }
    }

    async fn open_playlist(&self, id: String, name: String, turn: u64) {
        let Some(songs) = self.load_playlist(&id).await else {
            return;
        };
        self.with_client(|client| {
            let p = &mut client.playlists;
            if p.open_turn != turn {
                return;
            }
            let count = songs.len();
            p.songs = songs;
            p.loaded = Some(id);
            p.selected_song = (count > 0).then_some(0);
            p.focus = 1;
            client.notify(format!("Loaded playlist: {name} ({count} songs)"));
        })
        .await;
    }

    /// Save an edit, then show the server's list: after a failure the pane still
    /// holds the edit, and the next one would hit the wrong song.
    async fn save_playlist_edit(&self, id: String, req: DaemonRequest) {
        let songs = match self.client.request(req).await {
            Ok(DaemonResponse::PlaylistSongs(songs)) => Some(songs),
            Ok(_) => None,
            Err(e) => {
                self.report_failure(&e).await;
                Some(self.load_playlist(&id).await.unwrap_or_default())
            }
        };
        let mut cs = self.client_state.write().await;
        cs.playlists.editing = false;
        if let Some(songs) = songs {
            cs.playlists.reconcile(&id, songs);
        }
    }

    pub(super) async fn handle_playlist_picker_key(
        &self,
        key: event::KeyEvent,
    ) -> Result<(), Error> {
        let picked = self.with_state(|s| picker_step(s, key.code)).await;
        let Some((playlist_id, song_id)) = picked else {
            return Ok(());
        };
        self.detach(|app| async move {
            let id = playlist_id.clone();
            let add = DaemonRequest::AddSongToPlaylist {
                playlist_id,
                song_id,
            };
            if !app.send(add).await {
                return;
            }
            // A move saves the whole pane as the playlist, so the pane must hold the new song.
            let shown = app.client_state.read().await.playlists.loaded.as_ref() == Some(&id);
            if shown {
                if let Some(songs) = app.load_playlist(&id).await {
                    let mut cs = app.client_state.write().await;
                    cs.playlists.reconcile(&id, songs);
                }
            }
        })
        .await;
        Ok(())
    }
}

impl PlaylistsState {
    /// Show the server's songs of playlist `id`, if the pane still shows that playlist.
    fn reconcile(&mut self, id: &str, songs: Vec<Child>) {
        if self.loaded.as_deref() != Some(id) {
            return;
        }
        let last = songs.len().checked_sub(1);
        self.songs = songs;
        self.selected_song = last.map(|last| self.selected_song.unwrap_or(0).min(last));
    }
}

fn playlists_step(state: &mut AppState<'_>, key: &event::KeyEvent) -> Step {
    // The rename box and the delete prompt own every key while open.
    if state.client.playlists.renaming {
        return Step::Ask(rename_step(state, key.code));
    }
    if state.client.playlists.confirming_delete {
        return Step::Ask(delete_step(state, key.code));
    }
    let Some(act) = state.client.keymap.page_action(Page::Playlists, key) else {
        return DONE;
    };
    let p = &mut state.client.playlists;
    match act {
        Action::FocusNext => p.focus = (p.focus + 1) % 2,
        Action::FocusLeft => p.focus = 0,
        Action::FocusRight if !p.songs.is_empty() => {
            p.focus = 1;
            p.selected_song = p.selected_song.or(Some(0));
        }
        Action::Shuffle if !p.songs.is_empty() => {
            let mut songs = p.songs.clone();
            songs.shuffle(&mut rand::thread_rng());
            let mode = EnqueueMode::Replace { play_from: Some(0) };
            return Step::Ask(Ask::Now(state.play(songs, mode)));
        }
        _ if p.focus == 1 => return song_step(state, act),
        _ => return list_step(state, act),
    }
    DONE
}

/// A key on the playlist list (left pane).
fn list_step(state: &mut AppState<'_>, act: Action) -> Step {
    let len = state.daemon.library.playlists.len();
    let layout = &state.client.layout;
    let height = paging::pane_rows(layout.content_left.unwrap_or(layout.content));
    let p = &mut state.client.playlists;
    let highlighted = p
        .selected_playlist
        .and_then(|i| state.daemon.library.playlists.get(i));
    if let Some(jump) = act.jump() {
        p.selected_playlist = paging::jump_index(p.selected_playlist, len, height, jump);
        return DONE;
    }
    match act {
        Action::Up | Action::Down => {
            let down = act == Action::Down;
            p.selected_playlist = paging::step_index(p.selected_playlist, len, down);
        }
        Action::Activate => return open_step(state),
        Action::Enqueue if !p.songs.is_empty() => {
            let songs = p.songs.clone();
            let count = songs.len();
            state.client.notify(format!("Added {count} songs to queue"));
            return Step::Ask(Ask::Now(DaemonRequest::EnqueueSongs {
                songs,
                mode: EnqueueMode::Append,
            }));
        }
        Action::RenamePlaylist => {
            if let Some(playlist) = highlighted {
                p.rename_buf.clone_from(&playlist.name);
                p.renaming = true;
            }
        }
        Action::DeletePlaylist => p.confirming_delete = highlighted.is_some(),
        _ => {}
    }
    DONE
}

/// Open the highlighted playlist in the song pane.
pub(super) fn open_step(state: &mut AppState<'_>) -> Step {
    let p = &mut state.client.playlists;
    let Some(playlist) = p
        .selected_playlist
        .and_then(|i| state.daemon.library.playlists.get(i))
    else {
        return DONE;
    };
    p.open_turn = p.open_turn.wrapping_add(1);
    Step::Open {
        id: playlist.id.clone(),
        name: playlist.name.clone(),
        turn: p.open_turn,
    }
}

/// Play the song pane from row `at`.
pub(super) fn play_pane_step(state: &mut AppState<'_>, at: usize) -> Step {
    let songs = state.client.playlists.songs.clone();
    if at >= songs.len() {
        return DONE;
    }
    Step::Ask(Ask::Now(state.play(songs, EnqueueMode::PlayPicked(at))))
}

/// A key on the song pane (right).
fn song_step(state: &mut AppState<'_>, act: Action) -> Step {
    let layout = &state.client.layout;
    let height = paging::pane_rows(layout.content_right.unwrap_or(layout.content));
    let p = &mut state.client.playlists;
    if let Some(jump) = act.jump() {
        p.selected_song = paging::jump_index(p.selected_song, p.songs.len(), height, jump);
        return DONE;
    }
    match act {
        Action::Up | Action::Down => {
            let down = act == Action::Down;
            p.selected_song = paging::step_index(p.selected_song, p.songs.len(), down);
        }
        Action::Activate => {
            if let Some(at) = p.selected_song {
                return play_pane_step(state, at);
            }
        }
        Action::Enqueue | Action::PlayNext => return queue_song_step(state, act),
        Action::Remove => return remove_step(state),
        Action::MoveDown => return move_step(state, 1),
        Action::MoveUp => return move_step(state, -1),
        Action::StarSelected => {
            return Step::Ask(state.star_request().map_or(Ask::Nothing, Ask::Slow));
        }
        Action::AddToPlaylist => state.offer_playlists(),
        _ => {}
    }
    DONE
}

fn queue_song_step(state: &mut AppState<'_>, act: Action) -> Step {
    let p = &state.client.playlists;
    let Some(song) = p.selected_song.and_then(|i| p.songs.get(i)).cloned() else {
        return DONE;
    };
    let (label, mode) = if act == Action::PlayNext {
        ("Playing next", state.play_next_mode())
    } else {
        ("Added to queue", EnqueueMode::Append)
    };
    state.client.notify(format!("{label}: {}", song.title));
    Step::Ask(Ask::Now(DaemonRequest::EnqueueSongs {
        songs: vec![song],
        mode,
    }))
}

/// Start a change to the song pane: the playlist it belongs to, unless a change still saves.
fn begin_edit(state: &mut AppState<'_>) -> Option<String> {
    let id = state.client.playlists.loaded.clone()?;
    if state.client.playlists.editing {
        state
            .client
            .notify("The last playlist change is not saved yet");
        return None;
    }
    state.client.playlists.editing = true;
    Some(id)
}

fn remove_step(state: &mut AppState<'_>) -> Step {
    let p = &state.client.playlists;
    let Some(index) = p.selected_song.filter(|&i| i < p.songs.len()) else {
        return DONE;
    };
    let Some(id) = begin_edit(state) else {
        return DONE;
    };
    let p = &mut state.client.playlists;
    p.songs.remove(index);
    p.selected_song = p.songs.len().checked_sub(1).map(|last| index.min(last));
    state.client.notify("Removed song from playlist");
    let req = DaemonRequest::RemovePlaylistSong {
        playlist_id: id.clone(),
        index,
    };
    Step::Edit { id, req }
}

/// Move the highlighted song by `delta` (+1 down, -1 up) and save the new order.
fn move_step(state: &mut AppState<'_>, delta: isize) -> Step {
    let p = &state.client.playlists;
    let Some(from) = p.selected_song else {
        return DONE;
    };
    let Some(to) = from
        .checked_add_signed(delta)
        .filter(|to| from.max(*to) < p.songs.len())
    else {
        return DONE;
    };
    let Some(id) = begin_edit(state) else {
        return DONE;
    };
    let p = &mut state.client.playlists;
    p.songs.swap(from, to);
    p.selected_song = Some(to);
    let req = DaemonRequest::ReorderPlaylist {
        playlist_id: id.clone(),
        song_ids: p.songs.iter().map(|s| s.id.clone()).collect(),
    };
    Step::Edit { id, req }
}

fn highlighted_id(state: &AppState<'_>) -> Option<String> {
    let at = state.client.playlists.selected_playlist?;
    let playlist = state.daemon.library.playlists.get(at)?;
    Some(playlist.id.clone())
}

fn rename_step(state: &mut AppState<'_>, code: KeyCode) -> Ask {
    let p = &mut state.client.playlists;
    match code {
        KeyCode::Esc => {
            p.renaming = false;
            p.rename_buf.clear();
        }
        KeyCode::Backspace => {
            p.rename_buf.pop();
        }
        KeyCode::Char(c) => p.rename_buf.push(c),
        KeyCode::Enter => {
            p.renaming = false;
            let name = std::mem::take(&mut p.rename_buf).trim().to_string();
            if name.is_empty() {
                state.client.notify("Playlist name cannot be empty");
            } else if let Some(id) = highlighted_id(state) {
                state.client.notify(format!("Renamed playlist to: {name}"));
                return Ask::Slow(DaemonRequest::RenamePlaylist { id, name });
            }
        }
        _ => {}
    }
    Ask::Nothing
}

fn delete_step(state: &mut AppState<'_>, code: KeyCode) -> Ask {
    let id = highlighted_id(state);
    let p = &mut state.client.playlists;
    match code {
        KeyCode::Char('y' | 'Y') => {
            p.confirming_delete = false;
            let Some(id) = id else { return Ask::Nothing };
            if p.loaded.as_ref() == Some(&id) {
                p.songs.clear();
                p.selected_song = None;
                p.loaded = None;
            }
            // A load of this playlist that still runs must not show it again.
            p.open_turn = p.open_turn.wrapping_add(1);
            state.client.notify("Deleted playlist");
            return Ask::Slow(DaemonRequest::DeletePlaylist { id });
        }
        KeyCode::Char('n' | 'N') | KeyCode::Esc => p.confirming_delete = false,
        _ => {}
    }
    Ask::Nothing
}

/// A key on the add-to-playlist picker, which owns all input while open.
/// Enter returns the IDs of the chosen playlist and the held song.
fn picker_step(state: &mut AppState<'_>, code: KeyCode) -> Option<(String, String)> {
    let playlists = &state.daemon.library.playlists;
    let picker = &mut state.client.playlist_picker;
    match code {
        KeyCode::Esc => {
            picker.active = false;
            picker.song = None;
        }
        KeyCode::Up | KeyCode::Char('k') => picker.selected = picker.selected.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => {
            if picker.selected + 1 < playlists.len() {
                picker.selected += 1;
            }
        }
        KeyCode::Enter => {
            picker.active = false;
            let song = picker.song.take()?;
            let playlist = playlists.get(picker.selected)?;
            state
                .client
                .notify(format!("Added '{}' to {}", song.title, playlist.name));
            return Some((playlist.id.clone(), song.id));
        }
        _ => {}
    }
    None
}
