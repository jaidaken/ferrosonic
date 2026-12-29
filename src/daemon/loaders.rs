//! Subsonic delegate loaders: album, playlist, search, cover art.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use tracing::{debug, error};

use crate::daemon::core::DaemonCore;
use crate::error::Error;
use crate::ipc::protocol::DaemonEvent;

impl DaemonCore {
    /// Fetch an album's songs into the cache. The caller reports a failure.
    ///
    /// # Errors
    /// Returns an `Error` without a server, or if the server request fails.
    pub async fn load_album_songs(
        self: &Arc<Self>,
        album_id: &str,
    ) -> Result<Vec<crate::subsonic::models::Child>, Error> {
        // Serve cached songs so hovering rows in the tree does not re-hit the
        // network on every keystroke; the cache tracks star changes already.
        if let Some(songs) = self
            .state
            .read()
            .await
            .library
            .album_songs_cache
            .get(album_id)
        {
            return Ok(songs.clone());
        }
        let (client, gen) = self.server().await?;
        match client.get_album(album_id).await {
            Ok((_album, songs)) => {
                let cached = {
                    let state = &mut *self.state.write().await;
                    let current = self.cache_generation() == gen;
                    if current {
                        state
                            .library
                            .cache_album_songs(album_id.to_string(), songs.clone());
                    }
                    current
                };
                if cached {
                    self.emit(DaemonEvent::AlbumSongsChanged {
                        album_id: album_id.to_string(),
                        songs: songs.clone(),
                    });
                } else {
                    debug!("album {album_id} fetched across a library reset; not cached");
                }
                Ok(songs)
            }
            Err(e) => {
                error!("Failed to load album songs: {}", e);
                Err(Error::Subsonic(e))
            }
        }
    }

    /// Server-side search.
    ///
    /// # Errors
    /// Returns an `Error` without a server, or if the server request fails.
    pub async fn search(
        self: &Arc<Self>,
        query: &str,
        artist_count: u32,
        album_count: u32,
        song_count: u32,
    ) -> Result<crate::subsonic::models::SearchResult3, Error> {
        let (client, _) = self.server().await?;
        client
            .search3(query, artist_count, album_count, song_count)
            .await
            .map_err(|e| {
                error!("search3 failed: {}", e);
                Error::Subsonic(e)
            })
    }

    /// Fetch a playlist's songs into the cache. The caller reports a failure.
    ///
    /// # Errors
    /// Returns an `Error` without a server, or if the server request fails.
    pub async fn load_playlist_songs(
        self: &Arc<Self>,
        playlist_id: &str,
    ) -> Result<Vec<crate::subsonic::models::Child>, Error> {
        let (client, gen) = self.server().await?;
        match client.get_playlist(playlist_id).await {
            Ok((_pl, songs)) => {
                let cached = {
                    let state = &mut *self.state.write().await;
                    let current = self.cache_generation() == gen;
                    if current {
                        state
                            .library
                            .cache_playlist_songs(playlist_id.to_string(), songs.clone());
                    }
                    current
                };
                if cached {
                    self.emit(DaemonEvent::PlaylistSongsChanged {
                        playlist_id: playlist_id.to_string(),
                        songs: songs.clone(),
                    });
                } else {
                    debug!("playlist {playlist_id} fetched across a library reset; not cached");
                }
                Ok(songs)
            }
            Err(e) => {
                error!("Failed to load playlist songs: {}", e);
                Err(Error::Subsonic(e))
            }
        }
    }

    /// Returns empty on error so the caller renders no art.
    pub async fn get_cover_art(self: &Arc<Self>, id: &str, size: u32) -> Vec<u8> {
        let key = format!("{id}@{size}");
        {
            let mut cache = self.cover_art_cache.write().await;
            if let Some(bytes) = cache.get(&key) {
                return bytes.clone();
            }
        }
        let Some(client) = self.subsonic.read().await.clone() else {
            return Vec::new();
        };
        let epoch = self.cover_epoch.load(Ordering::Acquire);
        match client.get_cover_art(id, size).await {
            Ok(bytes) => {
                let mut cache = self.cover_art_cache.write().await;
                if self.cover_epoch.load(Ordering::Acquire) == epoch {
                    cache.insert(
                        key,
                        bytes.clone(),
                        crate::daemon::library::COVER_ART_CACHE_CAP,
                    );
                } else {
                    debug!("cover {id} fetched across a cover cache clear; not cached");
                }
                drop(cache);
                bytes
            }
            Err(e) => {
                error!("get_cover_art failed for {}: {}", id, e);
                Vec::new()
            }
        }
    }

    /// Lyrics of a song from the server; `None` when it has none or is not configured.
    ///
    /// # Errors
    /// Returns an `Error` if the server request fails.
    pub async fn get_lyrics(
        self: &Arc<Self>,
        id: &str,
        artist: &str,
        title: &str,
    ) -> Result<Option<crate::subsonic::models::Lyrics>, crate::error::Error> {
        let Some(client) = self.subsonic.read().await.clone() else {
            return Ok(None);
        };
        Ok(client.get_lyrics(id, artist, title).await?)
    }

    /// Drop all cached cover art so the next fetch re-pulls from the server,
    /// picking up artwork changed there. Called on a library refresh (which the
    /// TUI runs at startup) and whenever the queue is replaced.
    pub(super) async fn clear_cover_cache(&self) {
        let mut cache = self.cover_art_cache.write().await;
        cache.clear();
        // Under the cache lock: `get_cover_art` compares it under the same lock.
        self.cover_epoch.fetch_add(1, Ordering::Release);
        drop(cache);
    }
}
