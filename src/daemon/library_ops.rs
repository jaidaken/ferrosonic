//! Library cache mutation: refresh + star toggle + artist load.

use std::sync::Arc;

use tracing::{debug, error, info, warn};

use crate::daemon::core::DaemonCore;
use crate::daemon::state::DaemonState;
use crate::error::Error;
use crate::ipc::protocol::DaemonEvent;
use crate::subsonic::models::{Child, MAX_RATING};

impl DaemonCore {
    /// Re-fetch starred songs and broadcast the new list; `true` when stored.
    pub async fn refresh_starred(self: &Arc<Self>) -> bool {
        let Some((client, (gen_at_start, _))) = self.client_and_generation().await else {
            return false;
        };
        match client.get_starred_songs().await {
            Ok(songs) => {
                if self.config_gen_changed(gen_at_start) {
                    debug!("refresh_starred: config changed mid-request, discarding");
                    return false;
                }
                let mut state = self.state.write().await;
                state.library.starred_songs.clone_from(&songs);
                state.library.rebuild_starred_index();
                drop(state);
                self.emit(DaemonEvent::StarredChanged(songs));
                self.bump_library_version();
                true
            }
            Err(e) => {
                error!("Failed to load starred songs: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to load starred songs: {e}"),
                    is_error: true,
                });
                false
            }
        }
    }

    /// Re-fetch the internet radio stations and broadcast the new list; `true` when stored.
    pub async fn refresh_radio_stations(self: &Arc<Self>) -> bool {
        let Some((client, (gen_at_start, _))) = self.client_and_generation().await else {
            return false;
        };
        match client.get_internet_radio_stations().await {
            Ok(stations) => {
                if self.config_gen_changed(gen_at_start) {
                    debug!("refresh_radio_stations: config changed mid-request, discarding");
                    return false;
                }
                let entries: Vec<crate::subsonic::models::Child> = stations
                    .iter()
                    .filter_map(crate::subsonic::models::Child::from_radio_station)
                    .collect();
                let rejected = stations.len() - entries.len();
                if rejected > 0 {
                    warn!("Skipped {rejected} radio station(s): stream URL is not http(s)");
                }
                let mut state = self.state.write().await;
                state.library.radio_stations.clone_from(&entries);
                drop(state);
                self.emit(DaemonEvent::RadioStationsChanged(entries));
                self.bump_library_version();
                true
            }
            Err(e) => {
                error!("Failed to load radio stations: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to load radio stations: {e}"),
                    is_error: true,
                });
                false
            }
        }
    }

    /// Re-fetch the random-songs batch and broadcast the new list; `true` when stored.
    pub async fn refresh_random(self: &Arc<Self>) -> bool {
        let Some((client, (gen_at_start, _))) = self.client_and_generation().await else {
            return false;
        };
        match client.get_random_songs().await {
            Ok(songs) => {
                if self.config_gen_changed(gen_at_start) {
                    debug!("refresh_random: config changed mid-request, discarding");
                    return false;
                }
                let mut state = self.state.write().await;
                state.library.random_songs.clone_from(&songs);
                drop(state);
                self.emit(DaemonEvent::RandomChanged(songs));
                self.bump_library_version();
                true
            }
            Err(e) => {
                error!("Failed to load random songs: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to load random songs: {e}"),
                    is_error: true,
                });
                false
            }
        }
    }

    /// Re-fetch the artist index and broadcast the new list; `true` when stored.
    pub async fn refresh_artists(self: &Arc<Self>) -> bool {
        let Some((client, (gen_at_start, _))) = self.client_and_generation().await else {
            return false;
        };
        // Drop cached cover art so a refresh (or startup) re-pulls art that
        // changed on the server.
        self.clear_cover_cache().await;
        match client.get_artists().await {
            Ok(artists) => {
                if self.config_gen_changed(gen_at_start) {
                    debug!("refresh_artists: config changed mid-request, discarding");
                    return false;
                }
                let mut state = self.state.write().await;
                let count = artists.len();
                state.library.artists.clone_from(&artists);
                drop(state);
                info!("Loaded {} artists", count);
                self.emit(DaemonEvent::ArtistsChanged(artists));
                self.bump_library_version();
                true
            }
            Err(e) => {
                error!("Failed to load artists: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to load artists: {e}"),
                    is_error: true,
                });
                false
            }
        }
    }

    /// Re-fetch the playlist list and broadcast the new list; `true` when stored.
    pub async fn refresh_playlists(self: &Arc<Self>) -> bool {
        let Some((client, (gen_at_start, _))) = self.client_and_generation().await else {
            return false;
        };
        match client.get_playlists().await {
            Ok(playlists) => {
                if self.config_gen_changed(gen_at_start) {
                    debug!("refresh_playlists: config changed mid-request, discarding");
                    return false;
                }
                let mut state = self.state.write().await;
                let count = playlists.len();
                state.library.playlists.clone_from(&playlists);
                drop(state);
                info!("Loaded {} playlists", count);
                self.emit(DaemonEvent::PlaylistsChanged(playlists));
                self.bump_library_version();
                true
            }
            Err(e) => {
                error!("Failed to load playlists: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to load playlists: {e}"),
                    is_error: true,
                });
                false
            }
        }
    }

    /// Re-fetch the server's music folders and broadcast the new list; `true`
    /// when stored. On first run (the user has not chosen a library), default
    /// to the server's first (default) library rather than browsing all libraries.
    pub async fn refresh_music_folders(self: &Arc<Self>) -> bool {
        let Some((client, (gen_at_start, _))) = self.client_and_generation().await else {
            return false;
        };
        let folders = match client.get_music_folders().await {
            Ok(folders) => folders,
            Err(e) => {
                error!("Failed to load music folders: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to load music folders: {e}"),
                    is_error: true,
                });
                return false;
            }
        };
        if self.config_gen_changed(gen_at_start) {
            debug!("refresh_music_folders: config changed mid-request, discarding");
            return false;
        }
        let default_to = {
            let mut state = self.state.write().await;
            state.library.music_folders.clone_from(&folders);
            if state.config.music_folder_chosen {
                None
            } else {
                folders
                    .first()
                    .map(|f| f.id)
                    .filter(|id| state.config.music_folder_id != Some(*id))
            }
        };
        self.emit(DaemonEvent::MusicFoldersChanged(folders));
        if let Some(id) = default_to {
            if let Err(e) = self.apply_music_folder(Some(id), false).await {
                warn!("Could not apply the default library {id}: {e}");
            }
        }
        true
    }

    /// Select the library to browse (`None` = all); persist, re-scope the live
    /// client, and refetch the library so the UI reflects the new folder.
    ///
    /// # Errors
    /// Returns an `Error` if the server request fails.
    pub async fn set_music_folder(self: &Arc<Self>, id: Option<i64>) -> Result<(), Error> {
        self.apply_music_folder(id, true).await
    }

    /// Apply library `id` (`None` = all): persist, re-scope the live client, and
    /// refetch the library. `user_chosen` records an explicit pick so the
    /// first-run default no longer overrides it.
    async fn apply_music_folder(
        self: &Arc<Self>,
        id: Option<i64>,
        user_chosen: bool,
    ) -> Result<(), Error> {
        self.commit_config(|c| {
            c.music_folder_id = id;
            c.music_folder_chosen |= user_chosen;
        })
        .await?;
        {
            // Bump gen under the subsonic lock so any refresh in flight with the
            // previous folder is discarded by its config_gen_changed guard.
            let mut slot = self.subsonic.write().await;
            self.config_gen
                .fetch_add(1, std::sync::atomic::Ordering::Release);
            if let Some(client) = slot.as_mut() {
                client.set_music_folder(id);
            }
        }
        // After the client switch: subscribers reload at once, and must hit the new library.
        self.invalidate_library_caches().await;
        self.emit_config_changed().await;
        self.refresh_artists().await;
        self.refresh_random().await;
        Ok(())
    }

    /// Create playlist `name` from `song_ids`, then refresh so the new playlist
    /// lands in `state.library.playlists` and a `PlaylistsChanged` event fires.
    ///
    /// # Errors
    /// Returns an `Error` if the server request fails.
    pub async fn create_playlist(
        self: &Arc<Self>,
        name: &str,
        song_ids: &[String],
    ) -> Result<(), Error> {
        let Some(client) = self.subsonic.read().await.clone() else {
            return Err(Error::Subsonic(crate::error::SubsonicError::Api {
                code: 0,
                message: "Subsonic client not configured".to_string(),
            }));
        };
        client
            .create_playlist(name, song_ids)
            .await
            .map_err(Error::Subsonic)?;
        self.refresh_playlists().await;
        Ok(())
    }

    /// The configured Subsonic client, or a not-configured error.
    async fn subsonic_client(&self) -> Result<crate::subsonic::SubsonicClient, Error> {
        self.subsonic.read().await.clone().ok_or_else(|| {
            Error::Subsonic(crate::error::SubsonicError::Api {
                code: 0,
                message: "Subsonic client not configured".to_string(),
            })
        })
    }

    /// Rename playlist `id` to `name`, then refresh so `PlaylistsChanged` fires.
    ///
    /// # Errors
    /// Returns an `Error` if the server request fails.
    pub async fn rename_playlist(self: &Arc<Self>, id: &str, name: &str) -> Result<(), Error> {
        self.subsonic_client()
            .await?
            .rename_playlist(id, name)
            .await
            .map_err(Error::Subsonic)?;
        self.refresh_playlists().await;
        Ok(())
    }

    /// Delete playlist `id`, then refresh so `PlaylistsChanged` fires.
    ///
    /// # Errors
    /// Returns an `Error` if the server request fails.
    pub async fn delete_playlist(self: &Arc<Self>, id: &str) -> Result<(), Error> {
        self.subsonic_client()
            .await?
            .delete_playlist(id)
            .await
            .map_err(Error::Subsonic)?;
        self.refresh_playlists().await;
        Ok(())
    }

    /// Append `song_id` to playlist `playlist_id`; returns the refreshed songs.
    ///
    /// # Errors
    /// Returns an `Error` if the server request fails.
    pub async fn playlist_add_song(
        self: &Arc<Self>,
        playlist_id: &str,
        song_id: &str,
    ) -> Result<Vec<crate::subsonic::models::Child>, Error> {
        self.subsonic_client()
            .await?
            .playlist_add_song(playlist_id, song_id)
            .await
            .map_err(Error::Subsonic)?;
        let songs = self.load_playlist_songs(playlist_id).await;
        self.refresh_playlists().await;
        Ok(songs)
    }

    /// Remove the song at `index` from playlist `playlist_id`; returns the refreshed songs.
    ///
    /// # Errors
    /// Returns an `Error` if the server request fails.
    pub async fn playlist_remove_song(
        self: &Arc<Self>,
        playlist_id: &str,
        index: usize,
    ) -> Result<Vec<crate::subsonic::models::Child>, Error> {
        self.subsonic_client()
            .await?
            .playlist_remove_index(playlist_id, index)
            .await
            .map_err(Error::Subsonic)?;
        let songs = self.load_playlist_songs(playlist_id).await;
        self.refresh_playlists().await;
        Ok(songs)
    }

    /// Replace playlist `playlist_id`'s songs with `song_ids`, in order; returns the refreshed songs.
    ///
    /// # Errors
    /// Returns an `Error` if the server request fails.
    pub async fn playlist_reorder(
        self: &Arc<Self>,
        playlist_id: &str,
        song_ids: &[String],
    ) -> Result<Vec<crate::subsonic::models::Child>, Error> {
        self.subsonic_client()
            .await?
            .set_playlist_songs(playlist_id, song_ids)
            .await
            .map_err(Error::Subsonic)?;
        let songs = self.load_playlist_songs(playlist_id).await;
        self.refresh_playlists().await;
        Ok(songs)
    }

    /// Star or unstar `song_id`; returns the new starred state.
    ///
    /// # Errors
    /// Returns an `Error` if the server request fails.
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub async fn toggle_star_song(self: &Arc<Self>, song_id: &str) -> Result<bool, Error> {
        let Some((client, (gen_at_start, _))) = self.client_and_generation().await else {
            return Err(Error::Subsonic(crate::error::SubsonicError::Api {
                code: 0,
                message: "Subsonic client not configured".to_string(),
            }));
        };

        // R1: read currently_starred under the same write lock that will commit the toggle so a concurrent toggle cannot flip the bit between read and the cache mutation below.
        let (currently_starred, new_starred) = {
            let mut state = self.state.write().await;
            let was = song_is_starred(&state, song_id);
            let now = !was;
            apply_star_to_cached(&mut state, song_id, now);
            (was, now)
        };

        let rpc_result = if currently_starred {
            client.unstar_song(song_id).await
        } else {
            client.star_song(song_id).await
        };
        if let Err(e) = rpc_result {
            let mut state = self.state.write().await;
            apply_star_to_cached(&mut state, song_id, currently_starred);
            return Err(Error::Subsonic(e));
        }

        let refreshed = match client.get_starred_songs().await {
            Ok(list) => Some(list),
            Err(e) => {
                warn!("Post-toggle starred refresh failed: {}", e);
                None
            }
        };
        let is_stale = self.config_gen_changed(gen_at_start);

        let new_list = {
            let mut state = self.state.write().await;
            if let Some(list) = refreshed.as_ref() {
                if !is_stale {
                    state.library.starred_songs.clone_from(list);
                    state.library.rebuild_starred_index();
                }
            }
            state.library.starred_songs.clone()
        };
        self.emit(DaemonEvent::SongStarChanged {
            id: song_id.to_string(),
            starred: new_starred,
        });
        if refreshed.is_some() && !is_stale {
            self.emit(DaemonEvent::StarredChanged(new_list));
            self.bump_library_version();
        }
        Ok(new_starred)
    }

    /// Rate `song_id` 1 to 5, or 0 to clear; returns the stored rating.
    ///
    /// # Errors
    /// Returns an `Error` if `rating` is above 5, `song_id` is a radio station, or the
    /// server request fails.
    pub async fn set_song_rating(
        self: &Arc<Self>,
        song_id: &str,
        rating: u8,
    ) -> Result<Option<u8>, Error> {
        let reject = |message: &str| {
            Err(Error::Subsonic(crate::error::SubsonicError::Api {
                code: 0,
                message: message.to_string(),
            }))
        };
        if rating > MAX_RATING {
            return reject("Rating must be 0 to 5");
        }
        if song_id.starts_with(Child::RADIO_ID_PREFIX) {
            return reject("Radio stations cannot be rated");
        }
        let Some((client, _)) = self.client_and_generation().await else {
            return reject("Subsonic client not configured");
        };
        if let Err(e) = client.set_rating(song_id, rating).await {
            self.emit(DaemonEvent::Notification {
                message: format!("Failed to rate song: {e}"),
                is_error: true,
            });
            return Err(Error::Subsonic(e));
        }
        let stored = (rating > 0).then_some(rating);
        self.state.write().await.set_song_rating(song_id, stored);
        self.emit(DaemonEvent::SongRatingChanged {
            id: song_id.to_string(),
            rating: stored,
        });
        Ok(stored)
    }

    /// Fetch one artist's albums, cache and broadcast them, and return them.
    /// `None` when no server is configured or the fetch fails, so a caller
    /// never mistakes a failure for an artist with no albums.
    pub async fn load_artist(
        self: &Arc<Self>,
        artist_id: &str,
    ) -> Option<Vec<crate::subsonic::models::Album>> {
        let (client, gen) = self.client_and_generation().await?;
        match client.get_artist(artist_id).await {
            Ok((_artist, mut albums)) => {
                // Discography order: oldest original-release year first, undated last.
                albums.sort_by_key(|a| a.sort_year().unwrap_or(i32::MAX));
                let cached = {
                    let mut state = self.state.write().await;
                    let current = self.cache_generation() == gen;
                    if current {
                        let lib = &mut state.library;
                        crate::daemon::library::cache_insert(
                            &mut lib.albums_cache,
                            &mut lib.albums_cache_order,
                            artist_id.to_string(),
                            albums.clone(),
                            crate::daemon::library::ALBUMS_CACHE_CAP,
                        );
                    }
                    drop(state);
                    current
                };
                info!("Loaded {} albums for {}", albums.len(), artist_id);
                if cached {
                    self.emit(DaemonEvent::AlbumsChanged {
                        artist_id: artist_id.to_string(),
                        albums: albums.clone(),
                    });
                } else {
                    debug!("artist {artist_id} fetched across a library reset; not cached");
                }
                Some(albums)
            }
            Err(e) => {
                error!("Failed to load albums: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to load albums: {e}"),
                    is_error: true,
                });
                None
            }
        }
    }

    /// Fetch the full album library for the flat album-list view. The IPC
    /// caller gets the list in its reply; the daemon keeps no copy.
    pub async fn load_all_albums(self: &Arc<Self>) -> Vec<crate::subsonic::models::Album> {
        let Some(client) = self.subsonic.read().await.clone() else {
            return Vec::new();
        };
        match client.get_all_albums().await {
            Ok(albums) => {
                info!("Loaded {} albums (flat list)", albums.len());
                albums
            }
            Err(e) => {
                error!("Failed to load album list: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to load albums: {e}"),
                    is_error: true,
                });
                Vec::new()
            }
        }
    }
}

fn song_is_starred(daemon: &DaemonState, song_id: &str) -> bool {
    if daemon.library.starred_ids.contains(song_id) {
        return true;
    }
    // Fallback scan: per-song starred marker may live in queue, random, album_songs, playlist_songs caches only.
    daemon
        .library
        .starred_songs
        .iter()
        .chain(daemon.queue.iter())
        .chain(daemon.library.random_songs.iter())
        .chain(daemon.library.album_songs_cache.values().flatten())
        .chain(daemon.library.playlist_songs_cache.values().flatten())
        .any(|s| s.id == song_id && s.starred.is_some())
}

fn apply_star_to_cached(daemon: &mut DaemonState, song_id: &str, starred: bool) {
    let marker = if starred { Some("1".to_string()) } else { None };
    let lists: [&mut Vec<crate::subsonic::models::Child>; 2] =
        [&mut daemon.queue, &mut daemon.library.random_songs];
    for list in lists {
        for song in list.iter_mut() {
            if song.id == song_id {
                song.starred.clone_from(&marker);
            }
        }
    }
    for list in daemon.library.album_songs_cache.values_mut() {
        for song in list.iter_mut() {
            if song.id == song_id {
                song.starred.clone_from(&marker);
            }
        }
    }
    for list in daemon.library.playlist_songs_cache.values_mut() {
        for song in list.iter_mut() {
            if song.id == song_id {
                song.starred.clone_from(&marker);
            }
        }
    }
    if let Some(np) = daemon.now_playing.song.as_mut() {
        if np.id == song_id {
            np.starred.clone_from(&marker);
        }
    }
    sync_starred_songs(daemon, song_id, starred, marker);
}

fn sync_starred_songs(
    daemon: &mut DaemonState,
    song_id: &str,
    starred: bool,
    marker: Option<String>,
) {
    if starred {
        daemon.library.starred_ids.insert(song_id.to_string());
        let already = daemon.library.starred_songs.iter().any(|s| s.id == song_id);
        if already {
            for s in &mut daemon.library.starred_songs {
                if s.id == song_id {
                    s.starred.clone_from(&marker);
                }
            }
        } else {
            let source = daemon
                .queue
                .iter()
                .chain(daemon.library.random_songs.iter())
                .chain(daemon.library.album_songs_cache.values().flatten())
                .chain(daemon.library.playlist_songs_cache.values().flatten())
                .find(|s| s.id == song_id)
                .cloned();
            if let Some(mut s) = source {
                s.starred = marker;
                daemon.library.starred_songs.push(s);
            }
        }
    } else {
        daemon.library.starred_ids.remove(song_id);
        daemon.library.starred_songs.retain(|s| s.id != song_id);
    }
}
