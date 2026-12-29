use crossterm::event::{self, KeyCode};

use crate::error::Error;
use crate::ipc::DaemonResponse;

use super::input_songs::Ask;
use super::keys::Action;
use super::paging;
use super::{App, AppState, DaemonRequest, Page};

/// What a queue key leaves to do once the state locks are free.
enum Step {
    Ask(Ask),
    Save {
        name: String,
        song_ids: Vec<String>,
    },
    /// Clear the played songs. Holds the playing and the selected row, to keep
    /// the selection on the same song.
    ClearHistory(Option<(usize, usize)>),
}

const DONE: Step = Step::Ask(Ask::Nothing);

const fn now(req: DaemonRequest) -> Step {
    Step::Ask(Ask::Now(req))
}

impl App {
    pub(super) async fn handle_queue_key(&self, key: event::KeyEvent) -> Result<(), Error> {
        match self.with_state(|s| queue_step(s, &key)).await {
            Step::Ask(ask) => self.run_ask(ask).await,
            Step::Save { name, song_ids } => {
                self.detach(|app| async move { app.save_queue(name, song_ids).await })
                    .await;
            }
            Step::ClearHistory(rows) => return self.clear_history(rows).await,
        }
        Ok(())
    }

    async fn save_queue(&self, name: String, song_ids: Vec<String>) {
        let count = song_ids.len();
        let req = DaemonRequest::CreatePlaylist {
            name: name.clone(),
            song_ids,
        };
        let saved = self.client.request(req).await;
        let mut cs = self.client_state.write().await;
        match saved {
            Ok(_) => cs.notify(format!("Saved playlist: {name} ({count} songs)")),
            Err(_) => cs.notify_error(format!("Failed to save playlist: {name}")),
        }
    }

    async fn clear_history(&self, rows: Option<(usize, usize)>) -> Result<(), Error> {
        let reply = self
            .client
            .request(DaemonRequest::ClearQueueHistory)
            .await?;
        let DaemonResponse::HistoryCleared(removed) = reply else {
            return Ok(());
        };
        self.with_client(|client| {
            if removed == 0 {
                client.notify("No history to clear");
                return;
            }
            client.notify(format!("Cleared {removed} played songs"));
            if let Some((playing, selected)) = rows {
                client.queue_state.selected = Some(selected.saturating_sub(playing));
            }
        })
        .await;
        Ok(())
    }
}

/// Play queue row `at`.
pub(super) const fn play_row(state: &mut AppState<'_>, at: usize) -> DaemonRequest {
    state.client.next_play();
    DaemonRequest::PlayQueueIndex(at)
}

/// A key in the save-as-playlist name box, which owns all keys while open.
fn name_step(state: &mut AppState<'_>, code: KeyCode) -> Step {
    let q = &mut state.client.queue_state;
    match code {
        KeyCode::Esc => {
            q.naming_playlist = false;
            q.playlist_name.clear();
        }
        KeyCode::Backspace => {
            q.playlist_name.pop();
        }
        KeyCode::Char(c) => q.playlist_name.push(c),
        KeyCode::Enter => {
            let name = q.playlist_name.trim().to_string();
            if name.is_empty() {
                state.client.notify("Playlist name cannot be empty");
                return DONE;
            }
            q.naming_playlist = false;
            q.playlist_name.clear();
            // Stations are not library songs; createPlaylist rejects a radio: id.
            let queue = &state.daemon.queue;
            let songs = queue.iter().filter(|s| !s.is_radio());
            let song_ids: Vec<String> = songs.map(|s| s.id.clone()).collect();
            if song_ids.is_empty() {
                state.client.notify(if queue.is_empty() {
                    "Queue is empty"
                } else {
                    "Queue holds only radio stations"
                });
                return DONE;
            }
            return Step::Save { name, song_ids };
        }
        _ => {}
    }
    DONE
}

fn queue_step(state: &mut AppState<'_>, key: &event::KeyEvent) -> Step {
    if state.client.queue_state.naming_playlist {
        return name_step(state, key.code);
    }
    let Some(act) = state.client.keymap.page_action(Page::Queue, key) else {
        return DONE;
    };
    let queue = &state.daemon.queue;
    let len = queue.len();
    let height = paging::pane_rows(state.client.layout.content);
    let q = &mut state.client.queue_state;
    if let Some(jump) = act.jump() {
        q.selected = paging::jump_index(q.selected, len, height, jump);
        return DONE;
    }
    match act {
        Action::Up | Action::Down => {
            q.selected = paging::step_index(q.selected, len, act == Action::Down);
        }
        Action::Activate | Action::Remove | Action::MoveDown | Action::MoveUp => {
            let at = q.selected.filter(|&at| at < len);
            return at.map_or(DONE, |at| row_step(state, act, at));
        }
        Action::Shuffle => {
            state.client.notify("Queue shuffled");
            return now(DaemonRequest::ShuffleQueue);
        }
        Action::SavePlaylist if queue.is_empty() => state.client.notify("Queue is empty"),
        Action::SavePlaylist => {
            q.naming_playlist = true;
            q.playlist_name.clear();
        }
        Action::ClearHistory => {
            return Step::ClearHistory(state.daemon.queue_position.zip(q.selected));
        }
        Action::StarSelected => {
            return Step::Ask(state.star_request().map_or(Ask::Nothing, Ask::Slow));
        }
        Action::AddToPlaylist => state.offer_playlists(),
        _ => {}
    }
    DONE
}

/// Act on the selected queue row `at`.
fn row_step(state: &mut AppState<'_>, act: Action, at: usize) -> Step {
    let len = state.daemon.queue.len();
    let q = &mut state.client.queue_state;
    let to = match act {
        Action::Activate => return now(play_row(state, at)),
        Action::Remove => {
            if at + 1 == len {
                q.selected = at.checked_sub(1);
            }
            let title = &state.daemon.queue[at].title;
            state.client.notify(format!("Removed: {title}"));
            return now(DaemonRequest::RemoveFromQueue(at));
        }
        Action::MoveDown => Some(at + 1).filter(|&to| to < len),
        _ => at.checked_sub(1),
    };
    let Some(to) = to else { return DONE };
    q.selected = Some(to);
    now(DaemonRequest::MoveQueueItem { from: at, to })
}
