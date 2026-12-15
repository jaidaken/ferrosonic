//! Library page input. `handle_library_key` routes the overlay/mode keys (filter, view-toggle, folder-cycle, album-list) to focused sub-handlers, then runs one cohesive match over the tree-of-mixed-items view.
use crossterm::event::{self, KeyCode};
use tracing::info;

use crate::app::page_state::{AlbumSort, LibraryView};
use crate::error::Error;

use super::keys::Action;
use super::paging::{self, Jump};
use super::{App, AppState, DaemonRequest, EnqueueMode, Page};

use rand::seq::SliceRandom;
use rand::thread_rng;

impl App {
    // Cohesive tree/song key-match; the filter, view, folder, and album-list overlays already route out to sub-handlers. The remaining single match stays intact (splitting it adds per-arm allows, not clarity).
    #[allow(clippy::too_many_lines)]
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub(super) async fn handle_library_key(&self, key: event::KeyEvent) -> Result<(), Error> {
        use crate::ui::pages::library::{build_tree_items, TreeItem};

        let ds = self.daemon_state.read().await;

        let mut cs = self.client_state.write().await;

        let state = AppState {
            daemon: &ds,
            client: &mut cs,
        };

        if state.client.artists.filter_active {
            let _ = state;
            drop(cs);
            drop(ds);
            return self.handle_library_filter_key(key).await;
        }

        let act = state.client.keymap.page_action(Page::Library, &key);

        // 'v' toggles the left pane between the artist tree and the flat album
        // list; switching to the list loads it from the daemon on first use.
        if act == Some(Action::ViewToggle) {
            let _ = state;
            drop(cs);
            drop(ds);
            return self.handle_library_view_toggle().await;
        }

        // 'f' cycles the active library (music folder): All, then each folder.
        if act == Some(Action::FolderCycle) {
            let _ = state;
            drop(cs);
            drop(ds);
            return self.handle_library_folder_cycle().await;
        }

        // Album-list view, left pane: dedicated album navigation. Right-pane
        // (focus == 1) song keys fall through to the shared match below.
        if state.client.artists.view == LibraryView::AlbumList && state.client.artists.focus == 0 {
            let _ = state;
            drop(cs);
            drop(ds);
            return self.handle_album_list_key(act).await;
        }

        if let Some(jump) = act.and_then(Action::jump) {
            let _ = state;
            drop(cs);
            drop(ds);
            return self.jump_library_selection(jump).await;
        }

        match act {
            Some(Action::Search) => {
                state.client.artists.filter_active = true;
                // Start collapsed so matched artists don't dump their whole
                // catalog from stale tree expansion.
                state.client.artists.expanded.clear();
                state.client.artists.selected_index = Some(0);
            }
            Some(Action::ExitSearch) => {
                state.client.artists.exit_search();
            }
            Some(Action::FocusNext) => {
                state.client.artists.focus = (state.client.artists.focus + 1) % 2;
            }
            Some(Action::FocusLeft) => {
                state.client.artists.focus = 0;
            }
            Some(Action::FocusRight) if !state.client.artists.songs.is_empty() => {
                state.client.artists.focus = 1;
                if state.client.artists.selected_song.is_none() {
                    state.client.artists.selected_song = Some(0);
                }
            }
            Some(Action::Up) => {
                if state.client.artists.focus == 0 {
                    let tree_items = build_tree_items(&state);
                    let sel = step_tree_selection(
                        &tree_items,
                        state.client.artists.selected_index,
                        false,
                    );
                    state.client.artists.selected_index = sel;
                    let item = sel.and_then(|i| tree_items.get(i).cloned());
                    let _ = state;
                    drop(cs);
                    drop(ds);
                    self.load_pane_for_tree_item(item).await;
                    return Ok(());
                } else if let Some(sel) = state.client.artists.selected_song {
                    if sel > 0 {
                        state.client.artists.selected_song = Some(sel - 1);
                    }
                } else if !state.client.artists.songs.is_empty() {
                    state.client.artists.selected_song = Some(0);
                }
            }
            Some(Action::Down) => {
                if state.client.artists.focus == 0 {
                    let tree_items = build_tree_items(&state);
                    let sel =
                        step_tree_selection(&tree_items, state.client.artists.selected_index, true);
                    state.client.artists.selected_index = sel;
                    let item = sel.and_then(|i| tree_items.get(i).cloned());
                    let _ = state;
                    drop(cs);
                    drop(ds);
                    self.load_pane_for_tree_item(item).await;
                    return Ok(());
                }
                let max = state.client.artists.songs.len().saturating_sub(1);
                if let Some(sel) = state.client.artists.selected_song {
                    if sel < max {
                        state.client.artists.selected_song = Some(sel + 1);
                    }
                } else if !state.client.artists.songs.is_empty() {
                    state.client.artists.selected_song = Some(0);
                }
            }
            Some(Action::Shuffle) if state.client.artists.focus == 0 => {
                let tree_items = build_tree_items(&state);
                if let Some(idx) = state.client.artists.selected_index {
                    if let Some(item) = tree_items.get(idx) {
                        match item {
                            TreeItem::Artist {
                                artist,
                                expanded: _,
                                ..
                            } => {
                                let artist_id = artist.id.clone();
                                let artist_name = artist.name.clone();

                                let _ = state;
                                drop(cs);
                                drop(ds);

                                let albums_resp = self
                                    .client
                                    .request(DaemonRequest::LoadArtist(artist_id.clone()))
                                    .await;
                                let albums = match albums_resp {
                                    Ok(crate::ipc::DaemonResponse::ArtistAlbums(a)) => a,
                                    _ => Vec::new(),
                                };
                                if !albums.is_empty() {
                                    let mut artists_songs: Vec<_> = Vec::new();
                                    for album in albums {
                                        let songs = self.load_album(&album.id).await;
                                        artists_songs.extend(songs);
                                    }

                                    if artists_songs.is_empty() {
                                        let ds = self.daemon_state.read().await;
                                        let mut cs = self.client_state.write().await;
                                        let state = AppState {
                                            daemon: &ds,
                                            client: &mut cs,
                                        };
                                        state.client.notify_error(format!(
                                            "No songs found for {artist_name}",
                                        ));
                                        return Ok(());
                                    }

                                    artists_songs.shuffle(&mut thread_rng());

                                    let song_count = artists_songs.len();
                                    {
                                        let ds = self.daemon_state.read().await;
                                        let mut cs = self.client_state.write().await;
                                        let state = AppState {
                                            daemon: &ds,
                                            client: &mut cs,
                                        };
                                        state.client.notify(format!(
                                            "Shuffling {song_count} songs by {artist_name}"
                                        ));
                                    }

                                    return self
                                        .client
                                        .request(DaemonRequest::EnqueueSongs {
                                            songs: artists_songs,
                                            mode: EnqueueMode::Replace { play_from: Some(0) },
                                        })
                                        .await
                                        .map(|_| ())
                                        .map_err(Error::from);
                                }
                            }
                            TreeItem::Album { album } => {
                                let album_id = album.id.clone();
                                let album_name = album.name.clone();

                                let _ = state;
                                drop(cs);
                                drop(ds);

                                let songs = self.load_album(&album_id).await;
                                if songs.is_empty() {
                                    let ds = self.daemon_state.read().await;
                                    let mut cs = self.client_state.write().await;
                                    let state = AppState {
                                        daemon: &ds,
                                        client: &mut cs,
                                    };
                                    state.client.notify_error("Album has no songs");
                                    return Ok(());
                                }

                                let mut shuffled_songs = songs;
                                shuffled_songs.shuffle(&mut thread_rng());

                                {
                                    let ds = self.daemon_state.read().await;
                                    let mut cs = self.client_state.write().await;
                                    let state = AppState {
                                        daemon: &ds,
                                        client: &mut cs,
                                    };
                                    state.client.notify(format!("Shuffling {album_name}"));
                                }

                                return self
                                    .client
                                    .request(DaemonRequest::EnqueueSongs {
                                        songs: shuffled_songs,
                                        mode: EnqueueMode::Replace { play_from: Some(0) },
                                    })
                                    .await
                                    .map(|_| ())
                                    .map_err(Error::from);
                            }
                            TreeItem::Song { song } => {
                                let song = song.clone();
                                let title = song.title.clone();
                                let _ = state;
                                drop(cs);
                                drop(ds);
                                {
                                    let ds = self.daemon_state.read().await;
                                    let mut cs = self.client_state.write().await;
                                    let state = AppState {
                                        daemon: &ds,
                                        client: &mut cs,
                                    };
                                    state.client.notify(format!("Playing: {title}"));
                                }
                                return self
                                    .client
                                    .request(DaemonRequest::EnqueueSongs {
                                        songs: vec![song],
                                        mode: EnqueueMode::Replace { play_from: Some(0) },
                                    })
                                    .await
                                    .map(|_| ())
                                    .map_err(Error::from);
                            }
                            TreeItem::ArtistLabel { .. } | TreeItem::AlbumLabel { .. } => {}
                        }
                    }
                }
            }
            Some(Action::Activate) => {
                if state.client.artists.focus == 0 {
                    let tree_items = build_tree_items(&state);
                    if let Some(idx) = state.client.artists.selected_index {
                        if let Some(item) = tree_items.get(idx) {
                            match item {
                                TreeItem::Artist {
                                    artist, expanded, ..
                                } => {
                                    let artist_id = artist.id.clone();
                                    let artist_name = artist.name.clone();
                                    let was_expanded = *expanded;

                                    if was_expanded {
                                        state.client.artists.expanded.remove(&artist_id);
                                    } else if !state
                                        .daemon
                                        .library
                                        .albums_cache
                                        .contains_key(&artist_id)
                                    {
                                        let _ = state;
                                        drop(cs);
                                        drop(ds);
                                        if let Ok(crate::ipc::DaemonResponse::ArtistAlbums(_)) =
                                            self.client
                                                .request(DaemonRequest::LoadArtist(
                                                    artist_id.clone(),
                                                ))
                                                .await
                                        {
                                            // Cache + AlbumsChanged event already emitted by daemon.
                                            let ds = self.daemon_state.read().await;
                                            let mut cs = self.client_state.write().await;
                                            let state = AppState {
                                                daemon: &ds,
                                                client: &mut cs,
                                            };
                                            state.client.artists.expanded.insert(artist_id);
                                            info!("Loaded albums for {}", artist_name);
                                        } else {
                                            let ds = self.daemon_state.read().await;
                                            let mut cs = self.client_state.write().await;
                                            let state = AppState {
                                                daemon: &ds,
                                                client: &mut cs,
                                            };
                                            state.client.notify_error("Failed to load artist");
                                        }
                                        return Ok(());
                                    } else {
                                        state.client.artists.expanded.insert(artist_id);
                                    }
                                }
                                TreeItem::Album { album } => {
                                    let album_id = album.id.clone();
                                    let album_name = album.name.clone();
                                    let _ = state;
                                    drop(cs);
                                    drop(ds);

                                    let songs = self.load_album(&album_id).await;
                                    if songs.is_empty() {
                                        let ds = self.daemon_state.read().await;
                                        let mut cs = self.client_state.write().await;
                                        let state = AppState {
                                            daemon: &ds,
                                            client: &mut cs,
                                        };
                                        state.client.notify_error("Album has no songs");
                                        return Ok(());
                                    }

                                    {
                                        let ds = self.daemon_state.read().await;
                                        let mut cs = self.client_state.write().await;
                                        let state = AppState {
                                            daemon: &ds,
                                            client: &mut cs,
                                        };
                                        let count = songs.len();
                                        state.client.artists.songs.clone_from(&songs);
                                        state.client.artists.selected_song = Some(0);
                                        state.client.artists.focus = 1;
                                        state.client.notify(format!(
                                            "Playing album: {album_name} ({count} songs)"
                                        ));
                                    }
                                    let _ = self
                                        .client
                                        .request(DaemonRequest::EnqueueSongs {
                                            songs,
                                            mode: EnqueueMode::Replace { play_from: Some(0) },
                                        })
                                        .await;
                                    return Ok(());
                                }
                                TreeItem::Song { song } => {
                                    let song = song.clone();
                                    let title = song.title.clone();
                                    let _ = state;
                                    drop(cs);
                                    drop(ds);
                                    {
                                        let ds = self.daemon_state.read().await;
                                        let mut cs = self.client_state.write().await;
                                        let state = AppState {
                                            daemon: &ds,
                                            client: &mut cs,
                                        };
                                        state.client.notify(format!("Playing: {title}"));
                                    }
                                    let _ = self
                                        .client
                                        .request(DaemonRequest::EnqueueSongs {
                                            songs: vec![song],
                                            mode: EnqueueMode::Replace { play_from: Some(0) },
                                        })
                                        .await;
                                    return Ok(());
                                }
                                TreeItem::ArtistLabel { .. } | TreeItem::AlbumLabel { .. } => {}
                            }
                        }
                    }
                } else if let Some(idx) = state.client.artists.selected_song {
                    if idx < state.client.artists.songs.len() {
                        let songs = state.client.artists.songs.clone();
                        if let Some(song) = songs.get(idx) {
                            state.client.notify(format!("Playing: {}", song.title));
                        }
                        let _ = state;
                        drop(cs);
                        drop(ds);
                        let _ = self
                            .client
                            .request(DaemonRequest::EnqueueSongs {
                                songs,
                                mode: EnqueueMode::Replace {
                                    play_from: Some(idx),
                                },
                            })
                            .await;
                        return Ok(());
                    }
                }
            }
            Some(Action::Back) if state.client.artists.focus == 1 => {
                state.client.artists.focus = 0;
            }
            Some(Action::Enqueue) => {
                if state.client.artists.focus == 1 {
                    if let Some(idx) = state.client.artists.selected_song {
                        if let Some(song) = state.client.artists.songs.get(idx).cloned() {
                            let title = song.title.clone();
                            state.client.notify(format!("Added to queue: {title}"));
                            let _ = state;
                            drop(cs);
                            drop(ds);
                            let _ = self
                                .client
                                .request(DaemonRequest::EnqueueSongs {
                                    songs: vec![song],
                                    mode: EnqueueMode::Append,
                                })
                                .await;
                        }
                    }
                } else if state.client.artists.focus == 0
                    && !state.client.artists.filter.is_empty()
                    && state.client.artists.search_results.is_some()
                {
                    let tree_items = build_tree_items(&state);
                    if let Some(idx) = state.client.artists.selected_index {
                        if let Some(item) = tree_items.get(idx).cloned() {
                            let _ = state;
                            drop(cs);
                            drop(ds);
                            let songs = self.collect_songs_for(&item).await;
                            if !songs.is_empty() {
                                let count = songs.len();
                                {
                                    let ds = self.daemon_state.read().await;
                                    let mut cs = self.client_state.write().await;
                                    let state = AppState {
                                        daemon: &ds,
                                        client: &mut cs,
                                    };
                                    state.client.notify(format!("Added {count} songs to queue"));
                                }
                                let _ = self
                                    .client
                                    .request(DaemonRequest::EnqueueSongs {
                                        songs,
                                        mode: EnqueueMode::Append,
                                    })
                                    .await;
                            }
                            return Ok(());
                        }
                    }
                } else if !state.client.artists.songs.is_empty() {
                    let count = state.client.artists.songs.len();
                    let songs = state.client.artists.songs.clone();
                    state.client.notify(format!("Added {count} songs to queue"));
                    let _ = state;
                    drop(cs);
                    drop(ds);
                    let _ = self
                        .client
                        .request(DaemonRequest::EnqueueSongs {
                            songs,
                            mode: EnqueueMode::Append,
                        })
                        .await;
                }
            }
            Some(Action::PlayNext) => {
                let cur_pos = state.daemon.queue_position;
                if state.client.artists.focus == 1 {
                    if let Some(idx) = state.client.artists.selected_song {
                        if let Some(song) = state.client.artists.songs.get(idx).cloned() {
                            let title = song.title.clone();
                            state.client.notify(format!("Playing next: {title}"));
                            let _ = state;
                            drop(cs);
                            drop(ds);
                            let mode =
                                cur_pos.map_or(EnqueueMode::Append, EnqueueMode::InsertAfter);
                            let _ = self
                                .client
                                .request(DaemonRequest::EnqueueSongs {
                                    songs: vec![song],
                                    mode,
                                })
                                .await;
                        }
                    }
                } else if state.client.artists.focus == 0
                    && !state.client.artists.filter.is_empty()
                    && state.client.artists.search_results.is_some()
                {
                    let tree_items = build_tree_items(&state);
                    if let Some(idx) = state.client.artists.selected_index {
                        if let Some(item) = tree_items.get(idx).cloned() {
                            let _ = state;
                            drop(cs);
                            drop(ds);
                            let songs = self.collect_songs_for(&item).await;
                            if !songs.is_empty() {
                                let count = songs.len();
                                {
                                    let ds = self.daemon_state.read().await;
                                    let mut cs = self.client_state.write().await;
                                    let state = AppState {
                                        daemon: &ds,
                                        client: &mut cs,
                                    };
                                    state.client.notify(format!("Playing {count} songs next"));
                                }
                                let mode =
                                    cur_pos.map_or(EnqueueMode::Append, EnqueueMode::InsertAfter);
                                let _ = self
                                    .client
                                    .request(DaemonRequest::EnqueueSongs { songs, mode })
                                    .await;
                            }
                            return Ok(());
                        }
                    }
                } else if !state.client.artists.songs.is_empty() {
                    let count = state.client.artists.songs.len();
                    let songs = state.client.artists.songs.clone();
                    state.client.notify(format!("Playing {count} songs next"));
                    let _ = state;
                    drop(cs);
                    drop(ds);
                    let mode = cur_pos.map_or(EnqueueMode::Append, EnqueueMode::InsertAfter);
                    let _ = self
                        .client
                        .request(DaemonRequest::EnqueueSongs { songs, mode })
                        .await;
                }
            }
            Some(Action::StarSelected) if state.client.artists.focus == 1 => {
                let song_id = state
                    .client
                    .artists
                    .selected_song
                    .and_then(|idx| state.client.artists.songs.get(idx).map(|s| s.id.clone()));
                let _ = state;
                drop(cs);
                drop(ds);
                if let Some(id) = song_id {
                    let _ = self.client.request(DaemonRequest::ToggleStarSong(id)).await;
                }
                return Ok(());
            }
            Some(Action::AddToPlaylist) if state.client.artists.focus == 1 => {
                let idx = state.client.artists.selected_song;
                let song = idx.and_then(|i| state.client.artists.songs.get(i).cloned());
                if let Some(song) = song {
                    if state.daemon.library.playlists.is_empty() {
                        state.client.notify("No playlists to add to");
                    } else {
                        state.client.open_playlist_picker(song);
                    }
                }
            }
            Some(Action::StarSelected)
                if state.client.artists.focus == 0
                    && !state.client.artists.filter.is_empty()
                    && state.client.artists.search_results.is_some() =>
            {
                let tree_items = build_tree_items(&state);
                let song_id = state
                    .client
                    .artists
                    .selected_index
                    .and_then(|idx| tree_items.get(idx))
                    .and_then(|item| match item {
                        TreeItem::Song { song } => Some(song.id.clone()),
                        _ => None,
                    });
                let _ = state;
                drop(cs);
                drop(ds);
                if let Some(id) = song_id {
                    let _ = self.client.request(DaemonRequest::ToggleStarSong(id)).await;
                }
                return Ok(());
            }
            _ => {}
        }

        Ok(())
    }

    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    async fn handle_library_filter_key(&self, key: event::KeyEvent) -> Result<(), Error> {
        let ds = self.daemon_state.read().await;
        let mut cs = self.client_state.write().await;
        let state = AppState {
            daemon: &ds,
            client: &mut cs,
        };
        let mut scope_or_query_changed = false;
        match key.code {
            KeyCode::Esc => {
                state.client.artists.filter_active = false;
                state.client.artists.filter.clear();
                state.client.artists.search_results = None;
                let _ = state;
                drop(cs);
                drop(ds);
                return Ok(());
            }
            KeyCode::Enter => {
                state.client.artists.filter_active = false;
                let _ = state;
                drop(cs);
                drop(ds);
                return Ok(());
            }
            KeyCode::Backspace => {
                state.client.artists.filter.pop();
                scope_or_query_changed = true;
            }
            KeyCode::Char(c) => {
                state.client.artists.filter.push(c);
                scope_or_query_changed = true;
            }
            _ => {}
        }
        if !scope_or_query_changed {
            let _ = state;
            drop(cs);
            drop(ds);
            return Ok(());
        }
        state.client.artists.search_gen = state.client.artists.search_gen.wrapping_add(1);
        let gen = state.client.artists.search_gen;
        let query = state.client.artists.filter.clone();
        let _ = state;
        drop(cs);
        drop(ds);
        if query.is_empty() {
            let mut cs = self.client_state.write().await;
            cs.artists.search_results = None;
            return Ok(());
        }
        let client = self.client.clone();
        let client_state = self.client_state.clone();
        tokio::spawn(async move {
            let resp = client
                .request(DaemonRequest::Search {
                    query,
                    artist_count: 100,
                    album_count: 100,
                    song_count: 200,
                })
                .await;
            if let Ok(crate::ipc::DaemonResponse::SearchResults(r)) = resp {
                let mut cs = client_state.write().await;
                // Stale: user typed again since this request was issued.
                if cs.artists.search_gen == gen {
                    cs.artists.search_results = Some(r);
                }
            }
        });
        Ok(())
    }

    async fn handle_library_view_toggle(&self) -> Result<(), Error> {
        let ds = self.daemon_state.read().await;
        let mut cs = self.client_state.write().await;
        let state = AppState {
            daemon: &ds,
            client: &mut cs,
        };
        let to_album = state.client.artists.view == LibraryView::ArtistTree;
        state.client.artists.view = if to_album {
            LibraryView::AlbumList
        } else {
            LibraryView::ArtistTree
        };
        let need_load = to_album && state.client.artists.albums.is_empty();
        let sort = state.client.artists.album_sort;
        let _ = state;
        drop(cs);
        drop(ds);
        if need_load {
            // Fetch off the input path so a large library doesn't freeze the UI.
            let client = self.client.clone();
            let client_state = self.client_state.clone();
            tokio::spawn(async move {
                let albums = match client.request(DaemonRequest::LoadAllAlbums).await {
                    Ok(crate::ipc::DaemonResponse::AllAlbums(a)) => a,
                    _ => Vec::new(),
                };
                let first_id = {
                    let mut cs = client_state.write().await;
                    cs.artists.albums = albums;
                    sort_albums(&mut cs.artists.albums, sort);
                    cs.artists.album_selected = (!cs.artists.albums.is_empty()).then_some(0);
                    cs.artists.album_scroll_offset = 0;
                    cs.artists.albums.first().map(|a| a.id.clone())
                };
                if let Some(id) = first_id {
                    if let Ok(crate::ipc::DaemonResponse::AlbumSongs(songs)) =
                        client.request(DaemonRequest::LoadAlbum(id)).await
                    {
                        let mut cs = client_state.write().await;
                        cs.artists.selected_song = (!songs.is_empty()).then_some(0);
                        cs.artists.songs = songs;
                    }
                }
            });
        }
        Ok(())
    }

    async fn handle_library_folder_cycle(&self) -> Result<(), Error> {
        let ds = self.daemon_state.read().await;
        let mut cs = self.client_state.write().await;
        let state = AppState {
            daemon: &ds,
            client: &mut cs,
        };
        let folders = &state.daemon.library.music_folders;
        if folders.is_empty() {
            let _ = state;
            drop(cs);
            drop(ds);
            return Ok(());
        }
        let options: Vec<Option<i64>> = std::iter::once(None)
            .chain(folders.iter().map(|f| Some(f.id)))
            .collect();
        let cur = state.daemon.config.music_folder_id;
        let idx = options.iter().position(|o| *o == cur).unwrap_or(0);
        let next = options[(idx + 1) % options.len()];
        // Label fallback; explicit None=>"All" reads clearer than map_or_else here.
        #[allow(clippy::option_if_let_else)]
        let label = match next {
            None => "All".to_string(),
            Some(id) => folders
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.name.clone())
                .unwrap_or_default(),
        };
        state.client.notify(format!("Library: {label}"));
        let _ = state;
        drop(cs);
        drop(ds);
        let _ = self
            .client
            .request(DaemonRequest::SetMusicFolder(next))
            .await;
        Ok(())
    }

    /// Key handling for the flat album list (left pane, focus == 0).
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    async fn handle_album_list_key(&self, act: Option<Action>) -> Result<(), Error> {
        if let Some(jump) = act.and_then(Action::jump) {
            return self.jump_library_selection(jump).await;
        }

        match act {
            Some(Action::Sort) => {
                {
                    let mut cs = self.client_state.write().await;
                    let next = cs.artists.album_sort.next();
                    cs.artists.album_sort = next;
                    sort_albums(&mut cs.artists.albums, next);
                    cs.artists.album_selected = (!cs.artists.albums.is_empty()).then_some(0);
                    cs.artists.album_scroll_offset = 0;
                    let label = next.label();
                    cs.notify(format!("Sort: {label}"));
                }
                self.load_selected_album_into_pane().await;
            }
            Some(Action::Up) => {
                {
                    let mut cs = self.client_state.write().await;
                    if let Some(sel) = cs.artists.album_selected {
                        if sel > 0 {
                            cs.artists.album_selected = Some(sel - 1);
                        }
                    } else if !cs.artists.albums.is_empty() {
                        cs.artists.album_selected = Some(0);
                    }
                }
                self.load_selected_album_into_pane().await;
            }
            Some(Action::Down) => {
                {
                    let mut cs = self.client_state.write().await;
                    let max = cs.artists.albums.len().saturating_sub(1);
                    if let Some(sel) = cs.artists.album_selected {
                        if sel < max {
                            cs.artists.album_selected = Some(sel + 1);
                        }
                    } else if !cs.artists.albums.is_empty() {
                        cs.artists.album_selected = Some(0);
                    }
                }
                self.load_selected_album_into_pane().await;
            }
            Some(Action::Activate) => {
                let songs = {
                    let mut cs = self.client_state.write().await;
                    let songs = cs.artists.songs.clone();
                    if songs.is_empty() {
                        return Ok(());
                    }
                    cs.artists.focus = 1;
                    cs.artists.selected_song = Some(0);
                    let name = cs
                        .artists
                        .album_selected
                        .and_then(|i| cs.artists.albums.get(i))
                        .map(|a| a.name.clone())
                        .unwrap_or_default();
                    cs.notify(format!("Playing album: {} ({} songs)", name, songs.len()));
                    songs
                };
                let _ = self
                    .client
                    .request(DaemonRequest::EnqueueSongs {
                        songs,
                        mode: EnqueueMode::Replace { play_from: Some(0) },
                    })
                    .await;
            }
            Some(Action::FocusNext | Action::FocusRight) => {
                let mut cs = self.client_state.write().await;
                if !cs.artists.songs.is_empty() {
                    cs.artists.focus = 1;
                    if cs.artists.selected_song.is_none() {
                        cs.artists.selected_song = Some(0);
                    }
                }
            }
            Some(Action::Search) => {
                self.client_state.write().await.artists.filter_active = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// Page Up / Page Down / Home / End on the focused library pane: song list, album list or tree.
    async fn jump_library_selection(&self, jump: Jump) -> Result<(), Error> {
        use crate::ui::pages::library::build_tree_items;

        let ds = self.daemon_state.read().await;
        let mut cs = self.client_state.write().await;
        let state = AppState {
            daemon: &ds,
            client: &mut cs,
        };
        let content = state.client.layout.content;
        if state.client.artists.focus == 1 {
            let height = paging::pane_rows(state.client.layout.content_right.unwrap_or(content));
            state.client.artists.selected_song = paging::jump_index(
                state.client.artists.selected_song,
                state.client.artists.songs.len(),
                height,
                jump,
            );
            return Ok(());
        }
        let height = paging::pane_rows(state.client.layout.content_left.unwrap_or(content));
        if state.client.artists.view == LibraryView::AlbumList {
            state.client.artists.album_selected = paging::jump_index(
                state.client.artists.album_selected,
                state.client.artists.albums.len(),
                height,
                jump,
            );
            let _ = state;
            drop(cs);
            drop(ds);
            self.load_selected_album_into_pane().await;
            return Ok(());
        }
        let tree_items = build_tree_items(&state);
        let current = state.client.artists.selected_index;
        let target = paging::jump_index(current, tree_items.len(), height, jump)
            .and_then(|t| {
                paging::settle(t, tree_items.len(), jump.forward(), |i| {
                    is_selectable(&tree_items[i])
                })
            })
            .or(current);
        state.client.artists.selected_index = target;
        let item = target.and_then(|i| tree_items.get(i).cloned());
        let _ = state;
        drop(cs);
        drop(ds);
        self.load_pane_for_tree_item(item).await;
        Ok(())
    }

    /// Update the right pane to follow the highlighted tree row (focus stays on
    /// the tree). An album row shows its tracks; a song row shows that song's
    /// album with the song itself pre-selected so Right lands on it; anything
    /// else shows the playing queue.
    async fn load_pane_for_tree_item(&self, item: Option<crate::ui::pages::library::TreeItem>) {
        use crate::ui::pages::library::TreeItem;
        match item {
            Some(TreeItem::Album { album }) => {
                let songs = self.load_album(&album.id).await;
                if !songs.is_empty() {
                    let mut cs = self.client_state.write().await;
                    cs.artists.songs = songs;
                    cs.artists.selected_song = Some(0);
                }
            }
            Some(TreeItem::Song { song }) => {
                let album_songs = match song.parent.as_deref() {
                    Some(album_id) => self.load_album(album_id).await,
                    None => Vec::new(),
                };
                let mut cs = self.client_state.write().await;
                if let Some(idx) = album_songs.iter().position(|s| s.id == song.id) {
                    cs.artists.songs = album_songs;
                    cs.artists.selected_song = Some(idx);
                } else {
                    cs.artists.songs = vec![song];
                    cs.artists.selected_song = Some(0);
                }
            }
            _ => {
                let ds = self.daemon_state.read().await;
                let mut cs = self.client_state.write().await;
                cs.artists.songs.clone_from(&ds.queue);
                cs.artists.selected_song = ds.queue_position;
            }
        }
    }

    /// Load the currently-selected album's songs into the right pane so it
    /// follows the album-list cursor (focus stays on the list).
    pub(super) async fn load_selected_album_into_pane(&self) {
        let id = {
            let cs = self.client_state.read().await;
            cs.artists
                .album_selected
                .and_then(|i| cs.artists.albums.get(i))
                .map(|a| a.id.clone())
        };
        if let Some(id) = id {
            let songs = self.load_album(&id).await;
            let mut cs = self.client_state.write().await;
            cs.artists.selected_song = (!songs.is_empty()).then_some(0);
            cs.artists.songs = songs;
        }
    }

    async fn collect_songs_for(
        &self,
        item: &crate::ui::pages::library::TreeItem,
    ) -> Vec<crate::subsonic::models::Child> {
        use crate::ui::pages::library::TreeItem;
        match item {
            TreeItem::ArtistLabel { .. } | TreeItem::AlbumLabel { .. } => Vec::new(),
            TreeItem::Song { song } => vec![song.clone()],
            TreeItem::Album { album } => self.load_album(&album.id).await,
            TreeItem::Artist { artist, .. } => {
                let albums_resp = self
                    .client
                    .request(DaemonRequest::LoadArtist(artist.id.clone()))
                    .await;
                let albums = match albums_resp {
                    Ok(crate::ipc::DaemonResponse::ArtistAlbums(a)) => a,
                    _ => Vec::new(),
                };
                let mut all = Vec::new();
                for album in albums {
                    all.extend(self.load_album(&album.id).await);
                }
                all
            }
        }
    }
}

/// Sort the flat album list in place by the chosen order.
pub(super) fn sort_albums(albums: &mut [crate::subsonic::models::Album], sort: AlbumSort) {
    match sort {
        AlbumSort::Name => {
            albums.sort_by_key(|a| album_sort_key(&a.name));
        }
        AlbumSort::ReleaseDate => albums.sort_by_key(|a| a.sort_year().unwrap_or(i32::MAX)),
    }
}

/// Sort key for album names: lowercased, with leading non-alphanumerics
/// (quotes, brackets, parens) dropped so `"Heroes"` sorts under H, not first.
fn album_sort_key(name: &str) -> String {
    let trimmed = name.trim_start_matches(|c: char| !c.is_alphanumeric());
    let base = if trimmed.is_empty() { name } else { trimmed };
    base.to_lowercase()
}

/// False for the `ArtistLabel` / `AlbumLabel` headers the selection skips.
const fn is_selectable(item: &crate::ui::pages::library::TreeItem) -> bool {
    use crate::ui::pages::library::TreeItem;
    !matches!(
        item,
        TreeItem::ArtistLabel { .. } | TreeItem::AlbumLabel { .. }
    )
}

/// Step the tree selection one row, skipping non-selectable `ArtistLabel`
/// headers and clamping at the ends. `None` starts at the first selectable row.
fn step_tree_selection(
    items: &[crate::ui::pages::library::TreeItem],
    from: Option<usize>,
    down: bool,
) -> Option<usize> {
    let selectable = |i: usize| is_selectable(&items[i]);
    let Some(cur) = from else {
        return (0..items.len()).find(|&i| selectable(i));
    };
    if down {
        ((cur + 1)..items.len())
            .find(|&i| selectable(i))
            .or(Some(cur))
    } else {
        (0..cur).rev().find(|&i| selectable(i)).or(Some(cur))
    }
}
