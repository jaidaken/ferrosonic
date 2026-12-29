//! Library page input. A key becomes a `Step` while the state is locked; the
//! step then does what needs the daemon.
use crossterm::event::{self, KeyCode};
use rand::seq::SliceRandom;
use rand::thread_rng;
use tracing::info;

use crate::app::page_state::{AlbumSort, ArtistsState, LibraryView};
use crate::error::Error;
use crate::ipc::DaemonResponse;
use crate::subsonic::models::{Album, Artist, Child};
use crate::ui::pages::library::{build_tree_items, TreeItem};

use super::keys::Action;
use super::paging::{self, Jump};
use super::{App, AppState, DaemonRequest, EnqueueMode, Page};

/// What a library key or click leaves to do once the state locks are free.
pub(super) enum Step {
    Done,
    /// A request the daemon answers at once.
    Send(DaemonRequest),
    /// A request that waits for the music server.
    SendSlow(DaemonRequest),
    /// Everything else waits for the music server too.
    Load(Load),
    LoadAlbumList(AlbumSort),
    Search {
        query: String,
        gen: u64,
    },
}

/// Work that starts with a load from the music server.
pub(super) enum Load {
    /// Show the album of a tree row in the song pane.
    TreePane(Option<TreeItem>, u64),
    /// Show the highlighted album of the flat list in the song pane.
    AlbumPane,
    /// Load an artist's albums, then expand the artist.
    Expand(Artist),
    /// Play an album and open it in the song pane.
    PlayAlbum {
        album: Album,
        play: u64,
        pane: u64,
    },
    ShuffleAlbum {
        album: Album,
        play: u64,
    },
    ShuffleArtist {
        artist: Artist,
        play: u64,
    },
    /// Queue every song of a tree row.
    Queue {
        item: TreeItem,
        mode: EnqueueMode,
    },
}

impl App {
    pub(super) async fn handle_library_key(&self, key: event::KeyEvent) -> Result<(), Error> {
        let step = self.with_state(|s| library_step(s, &key)).await;
        self.run_library_step(step).await;
        Ok(())
    }

    pub(super) async fn run_library_step(&self, step: Step) {
        match step {
            Step::Done => {}
            Step::Send(req) => {
                self.send(req).await;
            }
            Step::SendSlow(req) => self.send_slow(req).await,
            Step::Load(load) => {
                self.detach(|app| async move { app.run_load(load).await })
                    .await;
            }
            Step::LoadAlbumList(sort) => self.spawn_album_list_load(sort),
            Step::Search { query, gen } => self.spawn_search(query, gen),
        }
    }

    async fn run_load(self, load: Load) {
        match load {
            Load::TreePane(item, turn) => self.load_pane_for_tree_item(item, turn).await,
            Load::AlbumPane => self.load_selected_album_into_pane().await,
            Load::Expand(artist) => self.load_and_expand(artist).await,
            Load::PlayAlbum { album, play, pane } => self.play_album(album, play, pane).await,
            Load::ShuffleAlbum { album, play } => {
                let Some(songs) = self.album_to_play(&album.id).await else {
                    return;
                };
                let done = format!("Shuffling {}", album.name);
                self.play_shuffled(songs, done, play).await;
            }
            Load::ShuffleArtist { artist, play } => {
                let Some(songs) = self.load_artist_songs(&artist.id).await else {
                    return;
                };
                if songs.is_empty() {
                    let msg = format!("No songs found for {}", artist.name);
                    self.client_state.write().await.notify_error(msg);
                    return;
                }
                let done = format!("Shuffling {} songs by {}", songs.len(), artist.name);
                self.play_shuffled(songs, done, play).await;
            }
            Load::Queue { item, mode } => {
                let songs = self.load_songs_of(item).await.unwrap_or_default();
                if songs.is_empty() {
                    return;
                }
                let msg = queued_message(songs.len(), &mode);
                self.client_state.write().await.notify(msg);
                self.send(DaemonRequest::EnqueueSongs { songs, mode }).await;
            }
        }
    }

    async fn load_and_expand(&self, artist: Artist) {
        if self.load_artist_albums(&artist.id).await.is_some() {
            info!("Loaded albums for {}", artist.name);
            // Cache + AlbumsChanged event already emitted by daemon.
            let mut cs = self.client_state.write().await;
            cs.artists.expanded.insert(artist.id);
        }
    }

    /// Songs of an album that is about to play. `None` when there are none; the user is told why.
    async fn album_to_play(&self, album_id: &str) -> Option<Vec<Child>> {
        let songs = self.load_album(album_id).await?;
        if songs.is_empty() {
            self.with_client(|client| client.notify_error("Album has no songs"))
                .await;
            return None;
        }
        Some(songs)
    }

    async fn play_album(&self, album: Album, play: u64, pane: u64) {
        let Some(songs) = self.album_to_play(&album.id).await else {
            return;
        };
        let newest = self
            .with_client(|client| {
                if client.play_turn != play {
                    return false;
                }
                if client.artists.show(songs.clone(), pane) {
                    client.artists.focus = 1;
                }
                let count = songs.len();
                client.notify(format!("Playing album: {} ({count} songs)", album.name));
                true
            })
            .await;
        if newest {
            self.replace_queue(songs).await;
        }
    }

    async fn play_shuffled(&self, mut songs: Vec<Child>, message: String, play: u64) {
        songs.shuffle(&mut thread_rng());
        let newest = self
            .with_client(|client| {
                let newest = client.play_turn == play;
                if newest {
                    client.notify(message);
                }
                newest
            })
            .await;
        if newest {
            self.replace_queue(songs).await;
        }
    }

    async fn replace_queue(&self, songs: Vec<Child>) {
        self.send(DaemonRequest::EnqueueSongs {
            songs,
            mode: EnqueueMode::Replace { play_from: Some(0) },
        })
        .await;
    }

    fn spawn_search(&self, query: String, gen: u64) {
        let app = self.twin();
        tokio::spawn(async move {
            let resp = app
                .client
                .request(DaemonRequest::Search {
                    query,
                    artist_count: 100,
                    album_count: 100,
                    song_count: 200,
                })
                .await;
            // Stale: user typed again since this request was issued.
            if app.client_state.read().await.artists.search_gen != gen {
                return;
            }
            let found = match resp {
                Ok(DaemonResponse::SearchResults(r)) => r,
                other => app
                    .report_load_failure("the search results", other)
                    .await
                    .unwrap_or_default(),
            };
            app.with_client(|client| {
                if client.artists.search_gen == gen {
                    client.artists.search_results = Some(found);
                }
            })
            .await;
        });
    }

    /// Fetch off the input path so a large library doesn't freeze the UI.
    fn spawn_album_list_load(&self, sort: AlbumSort) {
        let app = self.twin();
        tokio::spawn(async move {
            let albums = match app.client.request(DaemonRequest::LoadAllAlbums).await {
                Ok(DaemonResponse::AllAlbums(albums)) => Some(albums),
                other => app.report_load_failure("the album list", other).await,
            };
            let Some(albums) = albums else { return };
            let first = app
                .with_client(|client| client.artists.list_albums(albums, sort))
                .await;
            let Some((id, turn)) = first else { return };
            if let Some(songs) = app.load_album(&id).await {
                app.client_state.write().await.artists.show(songs, turn);
            }
        });
    }

    /// Update the right pane to follow the highlighted tree row (focus stays on
    /// the tree). An album row shows its tracks; a song row shows that song's
    /// album with the song itself pre-selected so Right lands on it; anything
    /// else shows the playing queue.
    async fn load_pane_for_tree_item(&self, item: Option<TreeItem>, turn: u64) {
        match item {
            Some(TreeItem::Album { album }) => {
                let songs = self.load_album(&album.id).await.unwrap_or_default();
                if !songs.is_empty() {
                    self.client_state.write().await.artists.show(songs, turn);
                }
            }
            Some(TreeItem::Song { song }) => {
                let album_songs = match song.parent.as_deref() {
                    Some(album_id) => self.load_album(album_id).await.unwrap_or_default(),
                    None => Vec::new(),
                };
                let at = album_songs.iter().position(|s| s.id == song.id);
                let songs = if at.is_some() {
                    album_songs
                } else {
                    vec![*song]
                };
                self.with_client(|client| {
                    if client.artists.show(songs, turn) {
                        client.artists.selected_song = at.or(Some(0));
                    }
                })
                .await;
            }
            _ => {
                self.with_state(|s| {
                    if s.client.artists.show(s.daemon.queue.clone(), turn) {
                        s.client.artists.selected_song = s.daemon.queue_position;
                    }
                })
                .await;
            }
        }
    }

    /// Load the currently-selected album's songs into the right pane so it
    /// follows the album-list cursor (focus stays on the list).
    async fn load_selected_album_into_pane(&self) {
        let wanted = self
            .with_client(|client| {
                let a = &mut client.artists;
                let id = selected_album(a).map(|album| album.id.clone());
                id.map(|id| (id, a.next_pane()))
            })
            .await;
        if let Some((id, turn)) = wanted {
            let songs = self.load_album(&id).await.unwrap_or_default();
            self.client_state.write().await.artists.show(songs, turn);
        }
    }

    /// Every song of an artist; `None` when a load failed.
    async fn load_artist_songs(&self, artist_id: &str) -> Option<Vec<Child>> {
        let mut all = Vec::new();
        for album in self.load_artist_albums(artist_id).await? {
            all.extend(self.load_album(&album.id).await?);
        }
        Some(all)
    }

    async fn load_songs_of(&self, item: TreeItem) -> Option<Vec<Child>> {
        match item {
            TreeItem::ArtistLabel { .. } | TreeItem::AlbumLabel { .. } => None,
            TreeItem::Song { song } => Some(vec![*song]),
            TreeItem::Album { album } => self.load_album(&album.id).await,
            TreeItem::Artist { artist, .. } => self.load_artist_songs(&artist.id).await,
        }
    }
}

impl ArtistsState {
    /// Fill the song pane, unless a newer change came first. Returns whether it did.
    fn show(&mut self, songs: Vec<Child>, turn: u64) -> bool {
        if self.pane_turn != turn {
            return false;
        }
        self.selected_song = (!songs.is_empty()).then_some(0);
        self.songs = songs;
        true
    }

    /// Fill the flat album list. Returns its first album and the pane change that shows it.
    fn list_albums(&mut self, albums: Vec<Album>, sort: AlbumSort) -> Option<(String, u64)> {
        self.albums = albums;
        select_first_album(self, sort);
        let id = self.albums.first()?.id.clone();
        Some((id, self.next_pane()))
    }

    /// Whether the tree shows search results.
    const fn searching(&self) -> bool {
        !self.filter.is_empty() && self.search_results.is_some()
    }

    fn focus_songs(&mut self) {
        if !self.songs.is_empty() {
            self.focus = 1;
            self.selected_song = self.selected_song.or(Some(0));
        }
    }
}

fn library_step(state: &mut AppState<'_>, key: &event::KeyEvent) -> Step {
    if state.client.artists.filter_active {
        return filter_step(&mut state.client.artists, key.code);
    }
    let Some(act) = state.client.keymap.page_action(Page::Library, key) else {
        return Step::Done;
    };
    if let Some(jump) = act.jump() {
        return jump_step(state, jump);
    }
    let a = &mut state.client.artists;
    let in_songs = a.focus == 1;
    match act {
        Action::ViewToggle => return toggle_view(a),
        Action::FolderCycle => return cycle_folder(state),
        // Album-list view, left pane: dedicated album navigation.
        _ if a.view == LibraryView::AlbumList && !in_songs => return album_list_step(state, act),
        Action::Search => {
            a.filter_active = true;
            // Start collapsed so matched artists don't dump their whole
            // catalog from stale tree expansion.
            a.expanded.clear();
            a.selected_index = Some(0);
        }
        Action::ExitSearch => a.exit_search(),
        Action::FocusNext => a.focus = (a.focus + 1) % 2,
        Action::FocusLeft => a.focus = 0,
        Action::FocusRight => a.focus_songs(),
        _ if in_songs => return song_pane_step(state, act),
        _ => return tree_step(state, act),
    }
    Step::Done
}

fn filter_step(a: &mut ArtistsState, code: KeyCode) -> Step {
    match code {
        KeyCode::Esc => {
            a.filter_active = false;
            a.filter.clear();
        }
        KeyCode::Enter => {
            a.filter_active = false;
            return Step::Done;
        }
        KeyCode::Backspace => {
            a.filter.pop();
        }
        KeyCode::Char(c) => a.filter.push(c),
        _ => return Step::Done,
    }
    // Bumped for an emptied box too, so an answer on its way cannot fill it again.
    a.search_gen = a.search_gen.wrapping_add(1);
    if a.filter.is_empty() {
        a.search_results = None;
        return Step::Done;
    }
    Step::Search {
        query: a.filter.clone(),
        gen: a.search_gen,
    }
}

/// Switch the left pane between the artist tree and the flat album list, which
/// is loaded on first use.
const fn toggle_view(a: &mut ArtistsState) -> Step {
    if matches!(a.view, LibraryView::AlbumList) {
        a.view = LibraryView::ArtistTree;
        return Step::Done;
    }
    a.view = LibraryView::AlbumList;
    if a.albums.is_empty() {
        Step::LoadAlbumList(a.album_sort)
    } else {
        Step::Done
    }
}

/// Cycle the active library (music folder): All, then each folder.
fn cycle_folder(state: &mut AppState<'_>) -> Step {
    let folders = &state.daemon.library.music_folders;
    if folders.is_empty() {
        return Step::Done;
    }
    let next = state.daemon.config.music_folder_id.map_or(0, |cur| {
        folders
            .iter()
            .position(|f| f.id == cur)
            .map_or(0, |at| at + 1)
    });
    let folder = folders.get(next);
    let label = folder.map_or("All", |f| f.name.as_str());
    state.client.notify(format!("Library: {label}"));
    Step::SendSlow(DaemonRequest::SetMusicFolder(folder.map(|f| f.id)))
}

/// Page Up / Page Down / Home / End on the focused library pane: song list, album list or tree.
fn jump_step(state: &mut AppState<'_>, jump: Jump) -> Step {
    let layout = &state.client.layout;
    let pane = if state.client.artists.focus == 1 {
        layout.content_right
    } else {
        layout.content_left
    };
    let height = paging::pane_rows(pane.unwrap_or(layout.content));
    let a = &mut state.client.artists;
    if a.focus == 1 {
        a.selected_song = paging::jump_index(a.selected_song, a.songs.len(), height, jump);
        return Step::Done;
    }
    if a.view == LibraryView::AlbumList {
        a.album_selected = paging::jump_index(a.album_selected, a.albums.len(), height, jump);
        return Step::Load(Load::AlbumPane);
    }
    let items = build_tree_items(state);
    let current = state.client.artists.selected_index;
    let target = paging::jump_index(current, items.len(), height, jump)
        .and_then(|t| paging::settle(t, items.len(), jump.forward(), |i| is_selectable(&items[i])))
        .or(current);
    select_tree_row(state, &items, target)
}

/// Highlight a tree row and let the song pane follow it.
fn select_tree_row(state: &mut AppState<'_>, items: &[TreeItem], row: Option<usize>) -> Step {
    let a = &mut state.client.artists;
    a.selected_index = row;
    let item = row.and_then(|i| items.get(i).cloned());
    Step::Load(Load::TreePane(item, a.next_pane()))
}

fn selected_album(a: &ArtistsState) -> Option<&Album> {
    a.album_selected.and_then(|i| a.albums.get(i))
}

fn select_first_album(a: &mut ArtistsState, sort: AlbumSort) {
    sort_albums(&mut a.albums, sort);
    a.album_selected = (!a.albums.is_empty()).then_some(0);
    a.album_scroll_offset = 0;
}

/// A key on the flat album list (left pane).
fn album_list_step(state: &mut AppState<'_>, act: Action) -> Step {
    let a = &mut state.client.artists;
    match act {
        Action::Sort => {
            a.album_sort = a.album_sort.next();
            select_first_album(a, a.album_sort);
            let label = a.album_sort.label();
            state.client.notify(format!("Sort: {label}"));
            Step::Load(Load::AlbumPane)
        }
        Action::Up | Action::Down => {
            let down = act == Action::Down;
            a.album_selected = paging::step_index(a.album_selected, a.albums.len(), down);
            Step::Load(Load::AlbumPane)
        }
        Action::Activate => {
            let Some(album) = selected_album(a).cloned() else {
                return Step::Done;
            };
            play_album_step(state, album)
        }
        Action::FocusNext | Action::FocusRight => {
            a.focus_songs();
            Step::Done
        }
        Action::Search => {
            a.filter_active = true;
            Step::Done
        }
        _ => Step::Done,
    }
}

pub(super) const fn play_album_step(state: &mut AppState<'_>, album: Album) -> Step {
    let play = state.client.next_play();
    let pane = state.client.artists.next_pane();
    Step::Load(Load::PlayAlbum { album, play, pane })
}

/// Play the song pane from row `at`.
pub(super) fn play_pane_step(state: &mut AppState<'_>, at: usize) -> Step {
    let songs = state.client.artists.songs.clone();
    let Some(song) = songs.get(at) else {
        return Step::Done;
    };
    state.client.notify(format!("Playing: {}", song.title));
    Step::Send(state.play(songs, EnqueueMode::PlayPicked(at)))
}

/// A key on the song pane (right).
fn song_pane_step(state: &mut AppState<'_>, act: Action) -> Step {
    let a = &mut state.client.artists;
    match act {
        Action::Up | Action::Down => {
            let down = act == Action::Down;
            a.selected_song = paging::step_index(a.selected_song, a.songs.len(), down);
        }
        Action::Back => a.focus = 0,
        Action::Activate => {
            if let Some(at) = a.selected_song {
                return play_pane_step(state, at);
            }
        }
        Action::Enqueue | Action::PlayNext => {
            let Some(song) = state.highlighted_song() else {
                return Step::Done;
            };
            return queue_song_step(state, song, act);
        }
        Action::StarSelected => {
            return state.star_request().map_or(Step::Done, Step::SendSlow);
        }
        Action::AddToPlaylist => state.offer_playlists(),
        _ => {}
    }
    Step::Done
}

fn queue_song_step(state: &mut AppState<'_>, song: Child, act: Action) -> Step {
    let (label, mode) = if act == Action::PlayNext {
        ("Playing next", state.play_next_mode())
    } else {
        ("Added to queue", EnqueueMode::Append)
    };
    state.client.notify(format!("{label}: {}", song.title));
    Step::Send(DaemonRequest::EnqueueSongs {
        songs: vec![song],
        mode,
    })
}

fn queued_message(count: usize, mode: &EnqueueMode) -> String {
    if matches!(mode, EnqueueMode::InsertAfter(_)) {
        format!("Playing {count} songs next")
    } else {
        format!("Added {count} songs to queue")
    }
}

/// A key on the artist tree (left pane).
fn tree_step(state: &mut AppState<'_>, act: Action) -> Step {
    let items = build_tree_items(state);
    let row = state.client.artists.selected_index;
    let item = row.and_then(|i| items.get(i));
    match act {
        Action::Up | Action::Down => {
            let to = step_tree_selection(&items, row, act == Action::Down);
            select_tree_row(state, &items, to)
        }
        Action::Shuffle => item.map_or(Step::Done, |item| shuffle_step(state, item)),
        Action::Activate => item.map_or(Step::Done, |item| activate_step(state, item)),
        Action::Enqueue | Action::PlayNext => {
            let mode = if act == Action::PlayNext {
                state.play_next_mode()
            } else {
                EnqueueMode::Append
            };
            if state.client.artists.searching() {
                return item
                    .cloned()
                    .map_or(Step::Done, |item| Step::Load(Load::Queue { item, mode }));
            }
            let songs = state.client.artists.songs.clone();
            if songs.is_empty() {
                return Step::Done;
            }
            state.client.notify(queued_message(songs.len(), &mode));
            Step::Send(DaemonRequest::EnqueueSongs { songs, mode })
        }
        Action::StarSelected => state.star_request().map_or(Step::Done, Step::SendSlow),
        _ => Step::Done,
    }
}

fn shuffle_step(state: &mut AppState<'_>, item: &TreeItem) -> Step {
    match item {
        TreeItem::Artist { artist, .. } => Step::Load(Load::ShuffleArtist {
            artist: artist.clone(),
            play: state.client.next_play(),
        }),
        TreeItem::Album { album } => Step::Load(Load::ShuffleAlbum {
            album: album.clone(),
            play: state.client.next_play(),
        }),
        TreeItem::Song { .. } | TreeItem::ArtistLabel { .. } | TreeItem::AlbumLabel { .. } => {
            activate_step(state, item)
        }
    }
}

/// Enter or a double click on a tree row: open an artist, play an album or a song.
pub(super) fn activate_step(state: &mut AppState<'_>, item: &TreeItem) -> Step {
    match item {
        TreeItem::Artist {
            artist, expanded, ..
        } => {
            let open = &mut state.client.artists.expanded;
            if *expanded {
                open.remove(&artist.id);
            } else if state.daemon.library.albums_cache.contains_key(&artist.id) {
                open.insert(artist.id.clone());
            } else {
                return Step::Load(Load::Expand(artist.clone()));
            }
            Step::Done
        }
        TreeItem::Album { album } => play_album_step(state, album.clone()),
        TreeItem::Song { song } => {
            state.client.notify(format!("Playing: {}", song.title));
            let songs = vec![(**song).clone()];
            Step::Send(state.play(songs, EnqueueMode::Replace { play_from: Some(0) }))
        }
        TreeItem::ArtistLabel { .. } | TreeItem::AlbumLabel { .. } => Step::Done,
    }
}

/// Sort the flat album list in place by the chosen order.
pub(super) fn sort_albums(albums: &mut [Album], sort: AlbumSort) {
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
const fn is_selectable(item: &TreeItem) -> bool {
    !matches!(
        item,
        TreeItem::ArtistLabel { .. } | TreeItem::AlbumLabel { .. }
    )
}

/// Step the tree selection one row, skipping non-selectable `ArtistLabel`
/// headers and clamping at the ends. `None` starts at the first selectable row.
fn step_tree_selection(items: &[TreeItem], from: Option<usize>, down: bool) -> Option<usize> {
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
