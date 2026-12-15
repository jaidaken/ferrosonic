//! Lyrics view state: open flag, scroll, per-song cache, and the off-thread fetch.

use std::collections::{HashMap, VecDeque};

use crate::ipc::{DaemonRequest, DaemonResponse};
use crate::subsonic::models::Lyrics;

use super::keys::Action;
use super::paging::Jump;
use super::App;

/// Songs whose lyrics stay cached; the oldest entry goes first.
pub const LYRICS_CACHE_CAP: usize = 32;

/// Fetch state of one song's lyrics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LyricsLoad {
    /// Request in flight.
    Loading,
    /// The server has no lyrics for the song.
    Missing,
    /// The request failed; retried when the view is reopened.
    Failed,
    /// Fetched lyrics.
    Ready(Lyrics),
}

/// Lyrics view state, kept in `ClientState`.
#[derive(Debug, Default)]
pub struct LyricsState {
    /// Whether the lyrics view replaces the page content.
    pub open: bool,
    /// First visible row of unsynced lyrics; the renderer clamps it.
    pub scroll: usize,
    cache: HashMap<String, LyricsLoad>,
    order: VecDeque<String>,
}

impl LyricsState {
    /// Cached fetch state of the song with this ID.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&LyricsLoad> {
        self.cache.get(id)
    }

    /// Store the fetch state of a song, evicting the oldest song past the cap.
    pub fn set(&mut self, id: String, load: LyricsLoad) {
        if self.cache.insert(id.clone(), load).is_none() {
            self.order.push_back(id);
            while self.order.len() > LYRICS_CACHE_CAP {
                if let Some(old) = self.order.pop_front() {
                    self.cache.remove(&old);
                }
            }
        }
    }

    /// Open the view at the top and forget failed fetches so they retry.
    pub fn open_view(&mut self) {
        self.open = true;
        self.scroll = 0;
        self.cache.retain(|_, v| *v != LyricsLoad::Failed);
        let cache = &self.cache;
        self.order.retain(|id| cache.contains_key(id));
    }

    /// Move unsynced lyrics up (`up`) or down by `rows`.
    pub const fn scroll_by(&mut self, rows: usize, up: bool) {
        self.scroll = if up {
            self.scroll.saturating_sub(rows)
        } else {
            self.scroll.saturating_add(rows)
        };
    }

    /// Apply a lyrics action (see `Keymap::lyrics_action`); true when it consumed the key. `page_rows` is the visible height.
    pub fn handle_action(&mut self, action: Option<Action>, page_rows: usize) -> bool {
        let Some(action) = action else {
            return false;
        };
        if !self.open {
            if action == Action::Lyrics {
                self.open_view();
                return true;
            }
            return false;
        }
        match action {
            Action::Lyrics | Action::LyricsClose => self.open = false,
            Action::Down => self.scroll_by(1, false),
            Action::Up => self.scroll_by(1, true),
            other => match other.jump() {
                Some(jump @ (Jump::PageUp | Jump::PageDown)) => {
                    self.scroll_by(page_rows, !jump.forward());
                }
                Some(Jump::Home) => self.scroll = 0,
                Some(Jump::End) => self.scroll = usize::MAX,
                None => return false,
            },
        }
        true
    }
}

impl App {
    /// While the view is open, fetch the playing song's lyrics once, off the UI thread.
    pub async fn poll_lyrics(&self) {
        let ds = self.daemon_state.read().await;
        let cs = self.client_state.read().await;
        let wanted = ds
            .now_playing
            .song
            .as_ref()
            .filter(|s| cs.lyrics.open && !s.is_radio() && cs.lyrics.get(&s.id).is_none())
            .map(|s| {
                (
                    s.id.clone(),
                    s.artist.clone().unwrap_or_default(),
                    s.title.clone(),
                )
            });
        drop(cs);
        drop(ds);
        let Some((id, artist, title)) = wanted else {
            return;
        };
        self.client_state
            .write()
            .await
            .lyrics
            .set(id.clone(), LyricsLoad::Loading);
        let client = self.client.clone();
        let client_state = self.client_state.clone();
        tokio::spawn(async move {
            let req = DaemonRequest::FetchLyrics {
                id: id.clone(),
                artist,
                title,
            };
            let load = match client.request(req).await {
                Ok(DaemonResponse::Lyrics(Some(lyrics))) => LyricsLoad::Ready(lyrics),
                Ok(DaemonResponse::Lyrics(None)) => LyricsLoad::Missing,
                _ => LyricsLoad::Failed,
            };
            client_state.write().await.lyrics.set(id, load);
        });
    }
}
