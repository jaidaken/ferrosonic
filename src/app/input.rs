use crossterm::event::{self, Event, KeyCode};

use crate::error::Error;

use super::keys::Action;
use super::paging;
use super::{App, AppState, DaemonRequest, Page, RatingTarget};

impl App {
    /// Handle terminal events. Pub for integration tests; production
    /// callers use `App::run`.
    ///
    /// # Errors
    /// Returns an `Error` if the daemon request fails.
    pub async fn handle_event(&mut self, event: Event) -> Result<(), Error> {
        match event {
            Event::Key(key) => {
                // Only handle key press events, ignore release and repeat
                if key.kind == event::KeyEventKind::Press {
                    self.handle_key(key).await
                } else {
                    Ok(())
                }
            }
            Event::Mouse(mouse) => self.handle_mouse(mouse).await,
            Event::Resize(_, _) => {
                if self.cava_parser.is_some() {
                    let (g, h, cava_h, view) = {
                        let mut cs = self.client_state.write().await;
                        cs.cava_screen.clear();
                        let td = cs.settings_state.current_theme();
                        (
                            td.cava_gradient.clone(),
                            td.cava_horizontal_gradient.clone(),
                            u32::from(cs.settings_state.cava_size),
                            cs.settings_state.cava_view,
                        )
                    };
                    self.start_cava(&g, &h, cava_h, view);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Route one key event to the active page handler.
    ///
    /// # Errors
    /// Returns an `Error` if the daemon request fails.
    // Cohesive single match/render; splitting would fragment one logical unit.
    #[allow(clippy::too_many_lines)]
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub async fn handle_key(&mut self, key: event::KeyEvent) -> Result<(), Error> {
        let ds = self.daemon_state.read().await;
        let mut cs = self.client_state.write().await;
        let state = AppState {
            daemon: &ds,
            client: &mut cs,
        };

        state.client.clear_notification();

        // Quit-confirm prompt: while it is up, only y/n/esc do anything.
        if state.client.quit_prompt {
            match key.code {
                KeyCode::Char('y' | 'Y') => {
                    state.client.quit_prompt = false;
                    state.client.request_quit();
                    let _ = state;
                    drop(cs);
                    drop(ds);
                    let _ = self.client.request(DaemonRequest::Shutdown).await;
                    return Ok(());
                }
                KeyCode::Char('n' | 'N') => {
                    state.client.quit_prompt = false;
                    state.client.request_quit();
                    return Ok(());
                }
                KeyCode::Esc => {
                    state.client.quit_prompt = false;
                    return Ok(());
                }
                _ => return Ok(()),
            }
        }

        // Add-to-playlist picker: while open, the overlay owns every key.
        if state.client.playlist_picker.active {
            let _ = state;
            drop(cs);
            drop(ds);
            return self.handle_playlist_picker_key(key).await;
        }

        // Rating prefix (`*` or `N`) was pressed: a 0-5 key rates, any other key cancels and acts normally.
        if let Some(target) = state.client.rating_target.take() {
            if key.code == KeyCode::Esc {
                return Ok(());
            }
            let rating = match key.code {
                KeyCode::Char(c) if key.modifiers.is_empty() => {
                    c.to_digit(6).and_then(|d| u8::try_from(d).ok())
                }
                _ => None,
            };
            if let Some(rating) = rating {
                let song = match target {
                    RatingTarget::Selected => state.highlighted_song(),
                    RatingTarget::Playing => state.daemon.now_playing.song.clone(),
                };
                let Some(id) = song.filter(|s| !s.is_radio()).map(|s| s.id) else {
                    state.client.notify("No song to rate");
                    return Ok(());
                };
                state.client.notify(if rating == 0 {
                    "Rating cleared".to_string()
                } else {
                    format!("Rated {rating}/5")
                });
                let _ = state;
                drop(cs);
                drop(ds);
                let _ = self
                    .client
                    .request(DaemonRequest::SetSongRating { id, rating })
                    .await;
                return Ok(());
            }
        }

        // Page-switch keys revert unsaved edits. A printable one (digits by default) gates too, but only after text-input routing declines it.
        let keymap = std::sync::Arc::clone(&state.client.keymap);
        let global = keymap.global_action(&key);
        let is_page_key = global.is_some_and(Action::is_page_switch);
        let is_function_key = is_page_key && !matches!(key.code, KeyCode::Char(_));
        let is_digit_page_key = is_page_key && !is_function_key;
        let mut revert_unsaved_edits = is_function_key;
        if !is_function_key {
            let is_server_text_field =
                state.client.page == Page::Server && state.client.server_state.selected_field <= 2;
            let is_filtering =
                state.client.page == Page::Library && state.client.artists.filter_active;
            let is_naming_playlist =
                state.client.page == Page::Queue && state.client.queue_state.naming_playlist;
            let is_editing_playlist = state.client.page == Page::Playlists
                && (state.client.playlists.renaming || state.client.playlists.confirming_delete);

            if is_server_text_field || is_filtering || is_naming_playlist || is_editing_playlist {
                let page = state.client.page;
                let _ = state;
                drop(cs);
                drop(ds);
                return match page {
                    Page::Server => self.handle_server_key(key).await,
                    Page::Library => self.handle_library_key(key).await,
                    Page::Queue => self.handle_queue_key(key).await,
                    Page::Playlists => self.handle_playlists_key(key).await,
                    _ => Ok(()),
                };
            }
            revert_unsaved_edits = is_digit_page_key;
        }
        if revert_unsaved_edits {
            if state.client.page == Page::Server {
                let cfg = state.daemon.config.clone();
                state.client.server_state.base_url = cfg.base_url;
                state.client.server_state.username = cfg.username;
                state.client.server_state.password = cfg.password;
                state.client.server_state.status = None;
            }
            if state.client.page == Page::Library && state.client.artists.filter_active {
                state.client.artists.filter_active = false;
            }
            if state.client.page == Page::Queue && state.client.queue_state.naming_playlist {
                state.client.queue_state.naming_playlist = false;
                state.client.queue_state.playlist_name.clear();
            }
            if state.client.page == Page::Playlists {
                state.client.playlists.renaming = false;
                state.client.playlists.rename_buf.clear();
                state.client.playlists.confirming_delete = false;
            }
        }

        let lyrics_action = keymap.lyrics_action(&key, state.client.lyrics.open);
        let page_rows = paging::pane_rows(state.client.layout.content);
        if state.client.lyrics.handle_action(lyrics_action, page_rows) {
            return Ok(());
        }

        match global {
            Some(Action::Quit) => {
                // Results showing but box not capturing: q backs out to the
                // tree. An active box routes q to the filter above (types q).
                if state.client.page == Page::Library && !state.client.artists.filter.is_empty() {
                    state.client.artists.exit_search();
                    return Ok(());
                }
                // A separate daemon outlives the TUI, so ask whether to stop it.
                if state.client.daemon_backed {
                    state.client.quit_prompt = true;
                } else {
                    state.client.request_quit();
                }
                return Ok(());
            }
            // Digits mirror F1-F6 by default: many terminals and multiplexers
            // swallow function keys. Text inputs are routed above, so digits still type there.
            Some(Action::PageLibrary) => {
                state.client.switch_page(Page::Library);
                return Ok(());
            }
            Some(Action::PageQueue) => {
                state.client.switch_page(Page::Queue);
                return Ok(());
            }
            Some(Action::PageQuickPlay) => {
                state.client.switch_page(Page::QuickPlay);
                return Ok(());
            }
            Some(Action::PagePlaylists) => {
                state.client.switch_page(Page::Playlists);
                return Ok(());
            }
            Some(Action::PageServer) => {
                state.client.switch_page(Page::Server);
                return Ok(());
            }
            Some(Action::PageSettings) => {
                state.client.switch_page(Page::Settings);
                return Ok(());
            }
            Some(Action::Pause) => {
                let _ = state;
                drop(cs);
                drop(ds);
                return self
                    .client
                    .request(DaemonRequest::TogglePause)
                    .await
                    .map(|_| ())
                    .map_err(Error::from);
            }
            // Volume: the plain actions step 1 %, the _5 actions step 5 %.
            Some(
                action @ (Action::VolumeDown
                | Action::VolumeUp
                | Action::VolumeDown5
                | Action::VolumeUp5),
            ) => {
                let step: i32 = match action {
                    Action::VolumeDown => -1,
                    Action::VolumeUp => 1,
                    Action::VolumeDown5 => -5,
                    _ => 5,
                };
                let target = (i32::from(state.daemon.config.volume) + step).clamp(0, 100);
                let _ = state;
                drop(cs);
                drop(ds);
                return self
                    .client
                    .request(DaemonRequest::SetVolume(target))
                    .await
                    .map(|_| ())
                    .map_err(Error::from);
            }
            Some(Action::Next) => {
                let _ = state;
                drop(cs);
                drop(ds);
                return self
                    .client
                    .request(DaemonRequest::Next)
                    .await
                    .map(|_| ())
                    .map_err(Error::from);
            }
            Some(Action::Prev) => {
                let _ = state;
                drop(cs);
                drop(ds);
                return self
                    .client
                    .request(DaemonRequest::Previous)
                    .await
                    .map(|_| ())
                    .map_err(Error::from);
            }
            Some(Action::StarPlaying) => {
                // A playing station has no server-side star; the request would be rejected silently.
                let song_id = state
                    .daemon
                    .now_playing
                    .song
                    .as_ref()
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
            // The lyrics view hides the page, so its song is the one on screen: the playing song.
            Some(Action::RateSelected) if !state.client.lyrics.open => {
                state.client.rating_target = Some(RatingTarget::Selected);
                state.client.notify("Rate selected song: 0-5 (0 clears)");
                return Ok(());
            }
            Some(Action::RatePlaying | Action::RateSelected) => {
                state.client.rating_target = Some(RatingTarget::Playing);
                state.client.notify("Rate playing song: 0-5 (0 clears)");
                return Ok(());
            }
            Some(Action::ShuffleLibrary) => {
                state.client.notify("Shuffling library...");
                let _ = state;
                drop(cs);
                drop(ds);
                let _ = self.client.request(DaemonRequest::ShuffleLibrary).await;
                return Ok(());
            }
            Some(Action::RandomAlbum) => {
                state.client.notify("Picking a random album...");
                let _ = state;
                drop(cs);
                drop(ds);
                let _ = self.client.request(DaemonRequest::PlayRandomAlbum).await;
                return Ok(());
            }
            Some(Action::Repeat) => {
                let new_mode = state.client.settings_state.repeat_mode.cycle();
                state.client.settings_state.repeat_mode = new_mode;
                state.client.notify(format!("Repeat: {}", new_mode.label()));
                let _ = state;
                drop(cs);
                drop(ds);
                let _ = self
                    .client
                    .request(DaemonRequest::SetRepeatMode(new_mode))
                    .await;
                return Ok(());
            }
            Some(Action::Refresh) => {
                state.client.notify("Refreshing...");
                let _ = state;
                drop(cs);
                drop(ds);
                self.load_initial_data().await;
                let ds = self.daemon_state.read().await;
                let mut cs = self.client_state.write().await;
                let state = AppState {
                    daemon: &ds,
                    client: &mut cs,
                };
                state.client.notify("Data refreshed");
                return Ok(());
            }
            _ => {}
        }

        // The lyrics view covers the page: its keys must not act unseen.
        if state.client.lyrics.open {
            return Ok(());
        }

        let page = state.client.page;
        let _ = state;
        drop(cs);
        drop(ds);
        match page {
            Page::QuickPlay => self.handle_songs_key(key).await,
            Page::Library => self.handle_library_key(key).await,
            Page::Queue => self.handle_queue_key(key).await,
            Page::Playlists => self.handle_playlists_key(key).await,
            Page::Server => self.handle_server_key(key).await,
            Page::Settings => self.handle_settings_key(key).await,
        }
    }
}
