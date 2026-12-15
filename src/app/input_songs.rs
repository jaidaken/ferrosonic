use crossterm::event::{self};

use crate::app::models::SongOption;
use crate::error::Error;

use super::keys::Action;
use super::paging;
use super::{App, AppState, DaemonRequest, EnqueueMode, Page};

impl App {
    // Empty arms kept per-variant explicit; merging would hide which enum cases are handled.
    #[allow(clippy::match_same_arms)]
    // Cohesive single match/render; splitting would fragment one logical unit.
    #[allow(clippy::too_many_lines)]
    pub(super) async fn handle_songs_key(&self, key: event::KeyEvent) -> Result<(), Error> {
        let ds = self.daemon_state.read().await;
        let mut cs = self.client_state.write().await;
        let state = AppState {
            daemon: &ds,
            client: &mut cs,
        };
        let act = state.client.keymap.page_action(Page::QuickPlay, &key);
        if let Some(jump) = act.and_then(Action::jump) {
            if state.client.songs.focus == 0 {
                const ORDER: [SongOption; 3] =
                    [SongOption::Starred, SongOption::Random, SongOption::Radio];
                let cur = state
                    .client
                    .songs
                    .selected_option
                    .as_ref()
                    .map_or(0, SongOption::index);
                let target = paging::jump_index(Some(cur), ORDER.len(), ORDER.len(), jump);
                if let Some(opt) = target.filter(|&i| i != cur).and_then(|i| ORDER.get(i)) {
                    state.client.songs.selected_option = Some(opt.clone());
                    state.client.songs.selected_index = None;
                    state.client.songs.scroll_offset = 0;
                    let request = opt.refresh_request();
                    let _ = state;
                    drop(cs);
                    drop(ds);
                    let _ = self.client.request(request).await;
                }
            } else {
                let height = paging::pane_rows(
                    state
                        .client
                        .layout
                        .content_right
                        .unwrap_or(state.client.layout.content),
                );
                let len = state.songs_list().len();
                state.client.songs.selected_index =
                    paging::jump_index(state.client.songs.selected_index, len, height, jump);
            }
            return Ok(());
        }

        match act {
            Some(Action::Up) => match state.client.songs.focus {
                0 => {
                    let prev = state
                        .client
                        .songs
                        .selected_option
                        .as_ref()
                        .and_then(SongOption::prev);
                    if let Some(opt) = prev {
                        state.client.songs.selected_option = Some(opt.clone());
                        state.client.songs.selected_index = None;
                        state.client.songs.scroll_offset = 0;
                        let _ = state;
                        drop(cs);
                        drop(ds);
                        let _ = self.client.request(opt.refresh_request()).await;
                    }
                }
                1 => {
                    if let Some(sel) = state.client.songs.selected_index {
                        if sel > 0 {
                            state.client.songs.selected_index = Some(sel - 1);
                        }
                    } else if !state.songs_list().is_empty() {
                        state.client.songs.selected_index = Some(0);
                    }
                }
                _ => {}
            },
            Some(Action::Down) => match state.client.songs.focus {
                0 => {
                    let next = state
                        .client
                        .songs
                        .selected_option
                        .as_ref()
                        .and_then(SongOption::next);
                    if let Some(opt) = next {
                        state.client.songs.selected_option = Some(opt.clone());
                        state.client.songs.selected_index = None;
                        state.client.songs.scroll_offset = 0;
                        let _ = state;
                        drop(cs);
                        drop(ds);
                        let _ = self.client.request(opt.refresh_request()).await;
                    }
                }
                1 => {
                    let max = state.songs_list().len().saturating_sub(1);
                    if let Some(sel) = state.client.songs.selected_index {
                        if sel < max {
                            state.client.songs.selected_index = Some(sel + 1);
                        }
                    } else if !state.songs_list().is_empty() {
                        state.client.songs.selected_index = Some(0);
                    }
                }
                _ => {}
            },
            Some(Action::Activate) => {
                let selected_song = state
                    .client
                    .songs
                    .selected_index
                    .filter(|&idx| idx < state.songs_list().len());

                let Some(selected_song) = selected_song else {
                    return Ok(());
                };

                let songs = state.songs_list().to_vec();
                let _ = state;
                drop(cs);
                drop(ds);

                return self
                    .client
                    .request(DaemonRequest::EnqueueSongs {
                        songs,
                        mode: EnqueueMode::Replace {
                            play_from: Some(selected_song),
                        },
                    })
                    .await
                    .map(|_| ())
                    .map_err(Error::from);
            }
            Some(Action::FocusNext) => {
                state.client.songs.focus = usize::from(state.client.songs.focus != 1);
            }
            Some(Action::FocusLeft) => {
                state.client.songs.focus = 0;
            }
            Some(Action::FocusRight) if !state.songs_list().is_empty() => {
                state.client.songs.focus = 1;
                if state.client.songs.selected_index.is_none() {
                    state.client.songs.selected_index = Some(0);
                }
            }
            Some(Action::StarSelected) => {
                // Radio stations are not server songs: nothing to star.
                let song_id = state
                    .client
                    .songs
                    .selected_index
                    .and_then(|idx| state.songs_list().get(idx))
                    .filter(|s| !s.is_radio())
                    .map(|s| s.id.clone());
                let _ = state;
                drop(cs);
                drop(ds);
                if let Some(id) = song_id {
                    let _ = self.client.request(DaemonRequest::ToggleStarSong(id)).await;
                }
                return Ok(());
            }
            Some(Action::AddToPlaylist) => {
                let idx = state.client.songs.selected_index;
                let song = idx
                    .and_then(|i| state.songs_list().get(i).cloned())
                    .filter(|s| !s.is_radio());
                if let Some(song) = song {
                    if state.daemon.library.playlists.is_empty() {
                        state.client.notify("No playlists to add to");
                    } else {
                        state.client.open_playlist_picker(song);
                    }
                }
            }
            _ => {}
        }

        Ok(())
    }
}
