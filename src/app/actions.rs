//! What the page handlers share: one lock point for the state, and requests to the daemon.
//!
//! A handler decides under the locks with a plain function on `AppState`, and
//! talks to the daemon after the locks are free.

use std::future::Future;

use super::{App, AppState, DaemonRequest, EnqueueMode};
use crate::app::client_state::ClientState;
use crate::subsonic::models::Child;

impl AppState<'_> {
    /// Request that plays or queues `songs`; a load that still runs may no longer play.
    pub(super) const fn play(&mut self, songs: Vec<Child>, mode: EnqueueMode) -> DaemonRequest {
        self.client.next_play();
        DaemonRequest::EnqueueSongs { songs, mode }
    }

    /// Where "play next" puts a song: behind the playing one, or last without one.
    pub(super) fn play_next_mode(&self) -> EnqueueMode {
        self.daemon
            .queue_position
            .map_or(EnqueueMode::Append, EnqueueMode::InsertAfter)
    }

    /// The song under the cursor. A radio station is not a song of the server:
    /// it takes no star, and no playlist takes it.
    fn server_song(&self) -> Option<Child> {
        self.highlighted_song().filter(|s| !s.is_radio())
    }

    /// Request that stars or unstars the song under the cursor.
    pub(super) fn star_request(&self) -> Option<DaemonRequest> {
        self.server_song()
            .map(|s| DaemonRequest::ToggleStarSong(s.id))
    }

    /// Open the add-to-playlist picker for the song under the cursor.
    pub(super) fn offer_playlists(&mut self) {
        let Some(song) = self.server_song() else {
            return;
        };
        if self.daemon.library.playlists.is_empty() {
            self.client.notify("No playlists to add to");
        } else {
            self.client.open_playlist_picker(song);
        }
    }
}

impl App {
    /// Run `f` with both states locked, in the declared order.
    pub(super) async fn with_state<R>(&self, f: impl FnOnce(&mut AppState<'_>) -> R + Send) -> R {
        let ds = self.daemon_state.read().await;
        let mut cs = self.client_state.write().await;
        f(&mut AppState {
            daemon: &ds,
            client: &mut cs,
        })
    }

    /// Run `f` with the client state locked.
    pub(super) async fn with_client<R>(&self, f: impl FnOnce(&mut ClientState) -> R + Send) -> R {
        f(&mut *self.client_state.write().await)
    }

    /// Do `work` that waits for the music server. The keys come back after
    /// `key_wait`; slow work goes on beside them and shows its result when it ends.
    pub(super) async fn detach<F>(&self, work: impl FnOnce(Self) -> F + Send)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut task = tokio::spawn(work(self.twin()));
        let ended = match self.key_wait {
            None => task.await,
            Some(wait) => match tokio::time::timeout(wait, &mut task).await {
                Ok(ended) => ended,
                Err(_still_runs) => return,
            },
        };
        if let Err(e) = ended {
            if e.is_panic() {
                std::panic::resume_unwind(e.into_panic());
            }
        }
    }

    /// Send a request that waits for the music server, see `detach`.
    pub(super) async fn send_slow(&self, req: DaemonRequest) {
        self.detach(|app| async move {
            app.send(req).await;
        })
        .await;
    }

    /// A handle on the same client and state, without the visualizer or the daemon core.
    fn twin(&self) -> Self {
        Self {
            core: None,
            client: self.client.clone(),
            daemon_state: self.daemon_state.clone(),
            client_state: self.client_state.clone(),
            cava_process: None,
            cava_pty_master: None,
            cava_parser: None,
            cava_config: None,
            cava_started: None,
            cava_refused: None,
            key_wait: None,
            cover_art: self.cover_art.clone(),
        }
    }
}
