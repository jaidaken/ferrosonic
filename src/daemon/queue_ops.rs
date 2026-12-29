//! Queue mutation: replace + play, move, clear-history, shuffle.

use std::sync::Arc;

use tracing::{error, info};

use crate::daemon::core::{DaemonCore, PlayMode};
use crate::daemon::state::DaemonState;
use crate::error::Error;
use crate::ipc::protocol::{DaemonEvent, EnqueueMode};
use crate::queue_filter::filter_songs;

/// ID of the song the current track auto-advances to (repeat-aware): the
/// song mpv must hold as its gapless preload.
fn auto_next_id(state: &DaemonState) -> Option<String> {
    let pos = state.queue_position?;
    let next = state.config.repeat_mode.next_auto(pos, state.queue.len())?;
    state.queue.get(next).map(|s| s.id.clone())
}

/// Text for the notification line after a filter dropped `removed` of `total` songs.
pub(super) fn skipped_message(removed: usize, total: usize) -> String {
    if removed == total {
        format!("Queue filter skipped all {total} songs, nothing added")
    } else if removed == 1 {
        "Queue filter skipped 1 song".to_string()
    } else {
        format!("Queue filter skipped {removed} songs")
    }
}

impl DaemonCore {
    /// Apply the config's queue filter to a bulk add. A single song is an explicit pick and
    /// passes untouched, as does the song a `PlayPicked` mode names. Returns the surviving songs and the
    /// mode (a start index follows its song), or `None` when every song was
    /// filtered, so the queue stays as it was. Notifies how many songs were skipped.
    pub async fn filter_enqueue(
        &self,
        songs: Vec<crate::subsonic::models::Child>,
        mode: EnqueueMode,
    ) -> Option<(Vec<crate::subsonic::models::Child>, EnqueueMode)> {
        if songs.len() <= 1 {
            return Some((songs, mode));
        }
        let rules = self.state.read().await.config.queue_rules();
        let total = songs.len();
        let (exempt, start) = match &mode {
            EnqueueMode::Replace { play_from } => (None, *play_from),
            EnqueueMode::PlayPicked(i) => (Some(*i), Some(*i)),
            EnqueueMode::Append | EnqueueMode::InsertAfter(_) => (None, None),
        };
        let out = filter_songs(&rules, songs, exempt, start);
        if out.removed > 0 {
            self.emit(DaemonEvent::Notification {
                message: skipped_message(out.removed, total),
                is_error: out.songs.is_empty(),
            });
        }
        if out.songs.is_empty() {
            return None;
        }
        let mode = match mode {
            EnqueueMode::Replace { .. } => EnqueueMode::Replace {
                play_from: out.start,
            },
            EnqueueMode::PlayPicked(_) => EnqueueMode::PlayPicked(out.start.unwrap_or(0)),
            other @ (EnqueueMode::Append | EnqueueMode::InsertAfter(_)) => other,
        };
        Some((out.songs, mode))
    }

    /// Replace queue + play target under a single state write lock so the queue cannot be mutated between the swap and the play setup. If `play_from` is None, only the queue is replaced.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control fails.
    pub async fn replace_queue_and_play(
        self: &Arc<Self>,
        songs: Vec<crate::subsonic::models::Child>,
        play_from: Option<usize>,
        mode: PlayMode,
    ) -> Result<(), Error> {
        let client_opt = self.subsonic.read().await.clone();

        let prepared = {
            let state = &mut *self.state.write().await;
            state.queue = songs;
            state.queue_position = None;
            match (play_from, client_opt) {
                (Some(idx), Some(client)) => self
                    .commit_play_state_in_lock(state, &client, idx)
                    .ok()
                    .map(|(s, u)| (s, u, idx)),
                _ => None,
            }
        };

        // New album: drop cached cover art so changed artwork shows fresh.
        self.clear_cover_cache().await;
        self.broadcast_queue_changed().await;

        let Some((song, stream_url, idx)) = prepared else {
            return Ok(());
        };

        let mode = mode.for_entry(&song);
        info!(
            "Playing: {} (queue pos {}) mode={:?}",
            song.title, idx, mode
        );

        self.dispatch_play(stream_url, idx, mode, 0.0).await?;
        self.emit_now_playing().await;
        self.emit_queue().await;
        self.spawn_fast_probe();
        Ok(())
    }

    /// Push the current queue to all subscribers.
    pub async fn broadcast_queue_changed(self: &Arc<Self>) {
        self.emit_queue().await;
    }

    /// Reorder; `queue_position` is adjusted to keep pointing at the same song.
    pub async fn move_queue_item(self: &Arc<Self>, from: usize, to: usize) {
        let mut state = self.state.write().await;
        let len = state.queue.len();
        if from >= len || to >= len || from == to {
            return;
        }
        let next_before = auto_next_id(&state);
        let song = state.queue.remove(from);
        state.queue.insert(to, song);
        if let Some(cur) = state.queue_position {
            let new_cur = if cur == from {
                to
            } else if from < cur && to >= cur {
                cur - 1
            } else if from > cur && to <= cur {
                cur + 1
            } else {
                cur
            };
            state.queue_position = Some(new_cur);
        }
        let next_changed = auto_next_id(&state) != next_before;
        drop(state);
        self.emit_queue().await;
        if next_changed {
            self.resync_gapless_preload().await;
        }
    }

    /// Drain entries before `queue_position`. Returns count removed.
    pub async fn clear_queue_history(self: &Arc<Self>) -> usize {
        let mut state = self.state.write().await;
        let Some(pos) = state.queue_position else {
            return 0;
        };
        if pos == 0 {
            return 0;
        }
        let removed = pos;
        let next_before = auto_next_id(&state);
        state.queue.drain(0..pos);
        state.queue_position = Some(0);
        let next_changed = auto_next_id(&state) != next_before;
        drop(state);
        self.emit_queue().await;
        // Repeat All on the last track wraps to queue[0], which this drained.
        if next_changed {
            self.resync_gapless_preload().await;
        }
        removed
    }

    /// Replace the queue with a shuffled random-songs batch and start playing.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control fails.
    pub async fn shuffle_library(self: &Arc<Self>) -> Result<(), Error> {
        let Some(client) = self.subsonic.read().await.clone() else {
            return Ok(());
        };
        let turn = self.next_play();
        let songs = match client.get_random_songs().await {
            Ok(s) if !s.is_empty() => s,
            Ok(_) => return Ok(()),
            Err(e) => {
                error!("Failed to load random songs: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to shuffle library: {e}"),
                    is_error: true,
                });
                return Ok(());
            }
        };
        let Some((queued, _)) = self
            .filter_enqueue(songs.clone(), EnqueueMode::Replace { play_from: Some(0) })
            .await
        else {
            return Ok(());
        };
        if !self.is_newest_play(turn) {
            return Ok(());
        }
        {
            let mut state = self.state.write().await;
            state.library.random_songs.clone_from(&songs);
            state.queue = queued;
            state.queue_position = None;
        }
        self.clear_cover_cache().await;
        self.emit(DaemonEvent::RandomChanged(songs));
        self.emit_queue().await;
        self.play_queue_position(0, PlayMode::Buffered).await
    }

    /// Replace the queue with one random album and start playing it.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control fails.
    pub async fn play_random_album(self: &Arc<Self>) -> Result<(), Error> {
        let Some(client) = self.subsonic.read().await.clone() else {
            return Ok(());
        };
        let turn = self.next_play();
        let album = match client.get_album_list2("random", 1, 0).await {
            Ok(mut albums) if !albums.is_empty() => albums.swap_remove(0),
            Ok(_) => {
                self.emit(DaemonEvent::Notification {
                    message: "No albums in the library".to_string(),
                    is_error: true,
                });
                return Ok(());
            }
            Err(e) => {
                error!("Failed to pick a random album: {}", e);
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to pick a random album: {e}"),
                    is_error: true,
                });
                return Ok(());
            }
        };
        let songs = match self.load_album_songs(&album.id).await {
            Ok(songs) => songs,
            Err(e) => {
                self.emit(DaemonEvent::Notification {
                    message: format!("Failed to load a random album: {e}"),
                    is_error: true,
                });
                return Ok(());
            }
        };
        if songs.is_empty() {
            return Ok(());
        }
        let Some((songs, EnqueueMode::Replace { play_from })) = self
            .filter_enqueue(songs, EnqueueMode::Replace { play_from: Some(0) })
            .await
        else {
            return Ok(());
        };
        if !self.is_newest_play(turn) {
            return Ok(());
        }
        self.emit(DaemonEvent::Notification {
            message: format!("Playing album: {} ({} songs)", album.name, songs.len()),
            is_error: false,
        });
        self.replace_queue_and_play(songs, play_from, PlayMode::Buffered)
            .await
    }

    /// Shuffle preserving the currently-playing track in place.
    pub async fn shuffle_queue(self: &Arc<Self>) {
        use rand::seq::SliceRandom;
        // Scope `thread_rng` (!Send) out of the await below.
        {
            let mut state = self.state.write().await;
            if state.queue.is_empty() {
                return;
            }
            let mut rng = rand::thread_rng();
            match state.queue_position {
                Some(cur) if cur < state.queue.len() => {
                    let current = state.queue.remove(cur);
                    state.queue.shuffle(&mut rng);
                    state.queue.insert(cur, current);
                }
                _ => state.queue.shuffle(&mut rng),
            }
        }
        self.emit_queue().await;
        self.resync_gapless_preload().await;
    }
}
