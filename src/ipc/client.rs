//! `DaemonClient` trait + `InProcessClient` dispatch.

use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::broadcast;
use tracing::warn;

use crate::daemon::core::PlayMode;
use crate::daemon::DaemonCore;
use crate::ipc::protocol::{DaemonEvent, DaemonRequest, DaemonResponse, EnqueueMode, IpcError};

/// TUI's view of the daemon: every command via `request`, every state
/// subscription via `subscribe`.
#[async_trait]
pub trait DaemonClient: Send + Sync {
    /// Send one command and await its reply.
    async fn request(&self, req: DaemonRequest) -> Result<DaemonResponse, IpcError>;
    /// Slow consumers may see `RecvError::Lagged`; resubscribe in that case.
    fn subscribe(&self) -> broadcast::Receiver<DaemonEvent>;
}

/// `DaemonClient` that calls a same-process `DaemonCore` directly (standalone mode).
pub struct InProcessClient {
    core: Arc<DaemonCore>,
}

impl InProcessClient {
    /// Wrap an existing core.
    pub const fn new(core: Arc<DaemonCore>) -> Self {
        Self { core }
    }

    /// Borrow the wrapped core.
    #[must_use]
    pub const fn core(&self) -> &Arc<DaemonCore> {
        &self.core
    }
}

#[async_trait]
impl DaemonClient for InProcessClient {
    async fn request(&self, req: DaemonRequest) -> Result<DaemonResponse, IpcError> {
        use DaemonRequest as Q;
        let core = &self.core;
        self.note_play(&req);
        match req {
            Q::Pause => done(core.pause_playback().await),
            Q::Resume => done(core.resume_playback().await),
            Q::TogglePause => done(core.toggle_pause().await),
            Q::Stop => done(core.stop_keep_queue().await),
            Q::Seek(pos) => done(core.seek(pos).await),
            Q::SeekRelative(off) => done(core.seek_relative(off).await),
            Q::Next => done(core.next_track().await),
            Q::Previous => done(core.prev_track().await),
            Q::SetVolume(v) => done(core.set_volume(v).await),
            Q::EnqueueSongs { songs, mode } => self.enqueue_songs(songs, mode).await,
            Q::PlayQueueIndex(pos) => done(core.play_queue_position(pos, PlayMode::Direct).await),
            Q::RemoveFromQueue(pos) => self.handle_remove_from_queue(pos).await,
            Q::ClearQueue => done(core.stop_playback().await),
            Q::ShuffleQueue => Ok(ack(core.shuffle_queue().await)),
            Q::ShuffleLibrary => done(core.shuffle_library().await),
            Q::PlayRandomAlbum => done(core.play_random_album().await),
            Q::MoveQueueItem { from, to } => Ok(ack(core.move_queue_item(from, to).await)),
            Q::ClearQueueHistory => {
                let removed = core.clear_queue_history().await;
                Ok(DaemonResponse::HistoryCleared(removed))
            }
            Q::RefreshStarred => Ok(refreshed(core.refresh_starred().await)),
            Q::RefreshRandom => Ok(refreshed(core.refresh_random().await)),
            Q::RefreshArtists => Ok(self.refresh_artists().await),
            Q::SetMusicFolder(id) => done(core.set_music_folder(id).await),
            Q::RefreshPlaylists => Ok(refreshed(core.refresh_playlists().await)),
            Q::RefreshRadioStations => Ok(refreshed(core.refresh_radio_stations().await)),
            Q::CreatePlaylist { name, song_ids } => {
                done(core.create_playlist(&name, &song_ids).await)
            }
            Q::RenamePlaylist { id, name } => done(core.rename_playlist(&id, &name).await),
            Q::DeletePlaylist { id } => done(core.delete_playlist(&id).await),
            Q::AddSongToPlaylist {
                playlist_id,
                song_id,
            } => playlist_reply(core.playlist_add_song(&playlist_id, &song_id).await),
            Q::RemovePlaylistSong { playlist_id, index } => {
                playlist_reply(core.playlist_remove_song(&playlist_id, index).await)
            }
            Q::ReorderPlaylist {
                playlist_id,
                song_ids,
            } => playlist_reply(core.playlist_reorder(&playlist_id, &song_ids).await),
            Q::ToggleStarSong(id) => done(core.toggle_star_song(&id).await),
            Q::SetSongRating { id, rating } => done(core.set_song_rating(&id, rating).await),
            Q::LoadArtist(id) => self.handle_load_artist(&id).await,
            Q::LoadAllAlbums => Ok(DaemonResponse::AllAlbums(core.load_all_albums().await)),
            Q::LoadAlbum(id) => Ok(DaemonResponse::AlbumSongs(core.load_album_songs(&id).await)),
            Q::LoadPlaylist(id) => playlist_reply(Ok(core.load_playlist_songs(&id).await)),
            Q::Search {
                query: q,
                artist_count,
                album_count,
                song_count,
            } => {
                let found = core.search(&q, artist_count, album_count, song_count);
                Ok(DaemonResponse::SearchResults(found.await))
            }

            Q::UpdateServerConfig {
                base_url,
                username,
                password,
            } => self.save_server(&base_url, &username, &password).await,
            Q::TestServerConnection {
                base_url,
                username,
                password,
            } => Ok(self.test_connection(&base_url, &username, &password).await),
            Q::SetTheme(name) => done(core.set_theme(&name).await),
            Q::SetCavaEnabled(on) => done(core.set_cava_enabled(on).await),
            Q::SetCavaSize(sz) => done(core.set_cava_size(sz).await),
            Q::SetReplayGain { mode, preamp_db } => {
                done(core.set_replay_gain(mode, preamp_db).await)
            }
            Q::SetCavaView(view) => done(core.set_cava_view(view).await),
            Q::SetDaemonEnabled(on) => done(core.set_daemon_enabled(on).await),
            Q::SetAutoContinue(on) => done(core.set_auto_continue(on).await),
            Q::SetScrobble(on) => done(core.set_scrobble(on).await),
            Q::SetNotifications(on) => done(core.set_notifications(on).await),
            Q::SetQueueFilterEnabled(on) => done(core.set_queue_filter_enabled(on).await),
            Q::SetRepeatMode(mode) => done(core.set_repeat_mode(mode).await),
            Q::SetCoverArtEnabled(on) => done(core.set_cover_art_enabled(on).await),
            Q::SetCoverArtSize(sz) => done(core.set_cover_art_size(sz).await),
            Q::FetchCoverArt { id, size } => self.handle_fetch_cover_art(&id, size).await,
            Q::FetchLyrics { id, artist, title } => {
                let lyrics = core.get_lyrics(&id, &artist, &title).await?;
                Ok(DaemonResponse::Lyrics(lyrics))
            }
            Q::Subscribe => Ok(ack(warn!("Subscribe sent as a request; ignored"))),
            Q::Snapshot => Ok(DaemonResponse::Snapshot(Box::new(core.snapshot().await))),
            Q::Shutdown => self.handle_shutdown().await,
            Q::Ping => Ok(DaemonResponse::Pong),
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<DaemonEvent> {
        self.core.subscribe()
    }
}

impl InProcessClient {
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    async fn enqueue_songs(
        &self,
        songs: Vec<crate::subsonic::models::Child>,
        mode: EnqueueMode,
    ) -> Result<DaemonResponse, IpcError> {
        let Some((songs, mode)) = self.core.filter_enqueue(songs, mode).await else {
            return Ok(DaemonResponse::Ok);
        };
        match mode {
            EnqueueMode::Replace { play_from } => self.replace_queue(songs, play_from).await?,
            EnqueueMode::PlayPicked(i) => self.replace_queue(songs, Some(i)).await?,
            EnqueueMode::Append => {
                let resync = {
                    let mut state = self.core.state.write().await;
                    let old_len = state.queue.len();
                    state.queue.extend(songs);
                    // The appended block becomes the next track only when the
                    // current track was the last entry.
                    matches!(state.queue_position, Some(cur) if cur + 1 == old_len)
                };
                self.core.broadcast_queue_changed().await;
                if resync {
                    self.core.resync_gapless_preload().await;
                }
            }
            EnqueueMode::InsertAfter(pos) => {
                let resync = {
                    let mut state = self.core.state.write().await;
                    let insert_at = (pos + 1).min(state.queue.len());
                    let n = songs.len();
                    for (i, song) in songs.into_iter().enumerate() {
                        state.queue.insert(insert_at + i, song);
                    }
                    // Keep the now-playing pointer on the same song; the gapless
                    // preload is stale only when we insert into the next slot.
                    let playing = state.queue_position;
                    if let Some(cur) = playing.filter(|&cur| insert_at <= cur) {
                        state.queue_position = Some(cur + n);
                    }
                    playing.is_some_and(|cur| insert_at == cur + 1)
                };
                self.core.broadcast_queue_changed().await;
                if resync {
                    self.core.resync_gapless_preload().await;
                }
            }
        }
        Ok(DaemonResponse::Ok)
    }

    async fn refresh_artists(&self) -> DaemonResponse {
        self.core.invalidate_library_caches().await;
        let artists = self.core.refresh_artists().await;
        let folders = self.core.refresh_music_folders().await;
        refreshed(artists && folders)
    }

    /// Something the user starts or stops outdates a random pick that still loads.
    fn note_play(&self, req: &DaemonRequest) {
        if matches!(
            req,
            DaemonRequest::PlayQueueIndex(_)
                | DaemonRequest::ClearQueue
                | DaemonRequest::EnqueueSongs {
                    mode: EnqueueMode::Replace { .. } | EnqueueMode::PlayPicked(_),
                    ..
                }
        ) {
            self.core.next_play();
        }
    }

    async fn save_server(
        &self,
        base_url: &str,
        username: &str,
        password: &crate::secret::Secret,
    ) -> Result<DaemonResponse, IpcError> {
        let saved = self
            .core
            .update_server_config(base_url, username, password)
            .await?;
        Ok(DaemonResponse::ServerConfigSaved(saved))
    }

    async fn test_connection(
        &self,
        base_url: &str,
        username: &str,
        password: &crate::secret::Secret,
    ) -> DaemonResponse {
        let (ok, message) = self
            .core
            .test_server_connection(base_url, username, password)
            .await;
        DaemonResponse::ConnectionTestResult { ok, message }
    }

    async fn replace_queue(
        &self,
        songs: Vec<crate::subsonic::models::Child>,
        play_from: Option<usize>,
    ) -> Result<(), IpcError> {
        self.core
            .replace_queue_and_play(songs, play_from, PlayMode::Buffered)
            .await
            .map_err(IpcError::from)
    }

    async fn handle_remove_from_queue(&self, pos: usize) -> Result<DaemonResponse, IpcError> {
        // State.write block sets the queue_position+state.Stopped sentinel before mpv touches, so position-tick poll sees state=Stopped and bails; lock order stays state-then-mpv with no overlap.
        let was_playing;
        let new_len;
        let must_stop;
        let removed_next_up;
        {
            let mut state = self.core.state.write().await;
            if pos >= state.queue.len() {
                return Ok(DaemonResponse::Ok);
            }
            was_playing = state.queue_position == Some(pos);
            // The gapless preload is stale only when the removed entry
            // was the next-up track (one past the current position).
            removed_next_up = pos > 0 && state.queue_position == Some(pos - 1);
            state.queue.remove(pos);
            new_len = state.queue.len();
            if let Some(cur) = state.queue_position {
                if pos < cur {
                    state.queue_position = Some(cur - 1);
                } else if pos == cur {
                    state.queue_position = None;
                }
            }
            must_stop = was_playing && pos >= new_len;
            if must_stop {
                state.now_playing.state = crate::daemon::state::PlaybackState::Stopped;
                state.now_playing.song = None;
                state.now_playing.position = 0.0;
                state.now_playing.duration = 0.0;
                state.now_playing.sample_rate = None;
                state.now_playing.bit_depth = None;
                state.now_playing.format = None;
                state.now_playing.channels = None;
            }
        }
        if must_stop {
            let mut mpv = self.core.mpv.lock().await;
            if let Err(e) = mpv.stop().await {
                tracing::error!("Failed to stop on remove: {}", e);
            }
        }
        if was_playing && !must_stop {
            self.core.play_queue_position(pos, PlayMode::Direct).await?;
        } else if must_stop {
            self.core.broadcast_now_playing().await;
            self.core.broadcast_queue_changed().await;
        } else {
            self.core.broadcast_queue_changed().await;
            if removed_next_up {
                self.core.resync_gapless_preload().await;
            }
        }
        Ok(DaemonResponse::Ok)
    }

    async fn handle_load_artist(&self, id: &str) -> Result<DaemonResponse, IpcError> {
        self.core
            .load_artist(id)
            .await
            .map(DaemonResponse::ArtistAlbums)
            .ok_or_else(|| IpcError::Daemon(format!("failed to load albums for artist {id}")))
    }

    async fn handle_fetch_cover_art(
        &self,
        id: &str,
        size: u32,
    ) -> Result<DaemonResponse, IpcError> {
        const MAX_SIZE: u32 = 2048;
        const MAX_ID_LEN: usize = 256;
        if id.len() > MAX_ID_LEN
            || id
                .chars()
                .any(|c| matches!(c, '/' | '?' | '#' | '\\') || c.is_control())
        {
            return Ok(DaemonResponse::CoverArt(Vec::new()));
        }
        let size = size.clamp(1, MAX_SIZE);
        let bytes = self.core.get_cover_art(id, size).await;
        Ok(DaemonResponse::CoverArt(bytes))
    }

    async fn handle_shutdown(&self) -> Result<DaemonResponse, IpcError> {
        let _ = self.core.event_tx.send(crate::ipc::DaemonEvent::Shutdown);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), self.core.quit_mpv()).await;
        // Stop the IPC accept loop so the daemon process actually exits;
        // without this it broadcasts Shutdown but keeps listening.
        self.core.request_shutdown();
        Ok(DaemonResponse::Ok)
    }
}

/// The reply to a request that cannot fail and has no result.
const fn ack((): ()) -> DaemonResponse {
    DaemonResponse::Ok
}

const fn refreshed(stored: bool) -> DaemonResponse {
    if stored {
        DaemonResponse::Ok
    } else {
        DaemonResponse::NotRefreshed
    }
}

// Collapse the common "run a fallible core call, reply Ok" dispatch arm. The
// success value is discarded (these requests reply with a plain Ok).
fn done<T>(r: Result<T, crate::error::Error>) -> Result<DaemonResponse, IpcError> {
    r?;
    Ok(DaemonResponse::Ok)
}

fn playlist_reply(
    songs: Result<Vec<crate::subsonic::models::Child>, crate::error::Error>,
) -> Result<DaemonResponse, IpcError> {
    Ok(DaemonResponse::PlaylistSongs(songs?))
}

impl From<crate::error::Error> for IpcError {
    fn from(e: crate::error::Error) -> Self {
        Self::Daemon(e.to_string())
    }
}
