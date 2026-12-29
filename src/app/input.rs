use crossterm::event::{self, Event, KeyCode};

use crate::app::client_state::Backend;
use crate::config::RepeatMode;
use crate::error::Error;
use crate::ipc::protocol::IpcError;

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
                if self.cava_active() {
                    self.restart_cava_soon();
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
    pub async fn handle_key(&mut self, key: event::KeyEvent) -> Result<(), Error> {
        match self.with_state(|s| route_key(s, &key)).await {
            Route::Done => {}
            Route::Send(req) => {
                self.send(req).await;
            }
            Route::SendSlow(req) => self.send_slow(req).await,
            Route::StopDaemon => self.stop_daemon().await,
            Route::Volume(percent) => return self.request_volume(percent).await,
            Route::Repeat { old, new } => {
                if !self.send(DaemonRequest::SetRepeatMode(new)).await {
                    let mut cs = self.client_state.write().await;
                    cs.settings_state.repeat_mode = old;
                }
            }
            Route::Refresh => {
                self.detach(|app| async move {
                    if app.load_initial_data().await {
                        app.client_state.write().await.notify("Data refreshed");
                    }
                })
                .await;
            }
            Route::Picker => return self.handle_playlist_picker_key(key).await,
            Route::Page(page) => {
                return match page {
                    Page::QuickPlay => self.handle_songs_key(key).await,
                    Page::Library => self.handle_library_key(key).await,
                    Page::Queue => self.handle_queue_key(key).await,
                    Page::Playlists => self.handle_playlists_key(key).await,
                    Page::Server => self.handle_server_key(key).await,
                    Page::Settings => self.handle_settings_key(key).await,
                };
            }
        }
        Ok(())
    }

    async fn stop_daemon(&self) {
        let stopped = self.client.request(DaemonRequest::Shutdown).await;
        let mut cs = self.client_state.write().await;
        match stopped {
            // The daemon may close the socket before its reply arrives.
            Ok(_) | Err(IpcError::Disconnected) => cs.request_quit(),
            Err(e) => cs.notify_error(format!("Daemon not stopped: {e}")),
        }
    }
}

/// Who handles a key, or what it does by itself.
enum Route {
    Done,
    /// A request the daemon answers at once.
    Send(DaemonRequest),
    /// A request that waits for the music server.
    SendSlow(DaemonRequest),
    StopDaemon,
    Volume(i32),
    Repeat {
        old: RepeatMode,
        new: RepeatMode,
    },
    Refresh,
    Picker,
    Page(Page),
}

fn route_key(state: &mut AppState<'_>, key: &event::KeyEvent) -> Route {
    state.client.clear_notification();

    // Quit-confirm prompt: while it is up, only y/n/esc do anything.
    if state.client.quit_prompt {
        return answer_quit_prompt(state, key.code);
    }
    // Add-to-playlist picker: while open, the overlay owns every key.
    if state.client.playlist_picker.active {
        return Route::Picker;
    }
    // Rating prefix (`*` or `N`) was pressed: a 0-5 key rates, any other key cancels and acts normally.
    if let Some(target) = state.client.rating_target.take() {
        if key.code == KeyCode::Esc {
            return Route::Done;
        }
        if let Some(rating) = rating_digit(key) {
            return rate(state, target, rating);
        }
    }

    // Page-switch keys revert unsaved edits. A printable one (digits by default) gates too, but only after text-input routing declines it.
    let keymap = std::sync::Arc::clone(&state.client.keymap);
    let global = keymap.global_action(key);
    let is_page_key = global.is_some_and(Action::is_page_switch);
    let is_function_key = is_page_key && !matches!(key.code, KeyCode::Char(_));
    if !is_function_key && takes_text(state) {
        return Route::Page(state.client.page);
    }
    if is_page_key {
        drop_unsaved_edits(state);
    }

    let lyrics_action = keymap.lyrics_action(key, state.client.lyrics.open);
    let page_rows = paging::pane_rows(state.client.layout.content);
    if state.client.lyrics.handle_action(lyrics_action, page_rows) {
        return Route::Done;
    }
    if let Some(route) = global.and_then(|act| global_route(state, act)) {
        return route;
    }
    // The lyrics view covers the page: its keys must not act unseen.
    if state.client.lyrics.open {
        return Route::Done;
    }
    Route::Page(state.client.page)
}

fn answer_quit_prompt(state: &mut AppState<'_>, code: KeyCode) -> Route {
    match code {
        KeyCode::Char('y' | 'Y') => {
            state.client.quit_prompt = false;
            return Route::StopDaemon;
        }
        KeyCode::Char('n' | 'N') => {
            state.client.quit_prompt = false;
            state.client.request_quit();
        }
        KeyCode::Esc => state.client.quit_prompt = false,
        _ => {}
    }
    Route::Done
}

fn rating_digit(key: &event::KeyEvent) -> Option<u8> {
    match key.code {
        KeyCode::Char(c) if key.modifiers.is_empty() => {
            c.to_digit(6).and_then(|d| u8::try_from(d).ok())
        }
        _ => None,
    }
}

fn rate(state: &mut AppState<'_>, target: RatingTarget, rating: u8) -> Route {
    let song = match target {
        RatingTarget::Selected => state.highlighted_song(),
        RatingTarget::Playing => state.daemon.now_playing.song.clone(),
    };
    let Some(id) = song.filter(|s| !s.is_radio()).map(|s| s.id) else {
        state.client.notify("No song to rate");
        return Route::Done;
    };
    state.client.notify(if rating == 0 {
        "Rating cleared".to_string()
    } else {
        format!("Rated {rating}/5")
    });
    Route::SendSlow(DaemonRequest::SetSongRating { id, rating })
}

/// Whether the page has a text box or prompt open that owns every key.
const fn takes_text(state: &AppState<'_>) -> bool {
    let c = &*state.client;
    match c.page {
        Page::Server => c.server_state.selected_field <= 2,
        Page::Library => c.artists.filter_active,
        Page::Queue => c.queue_state.naming_playlist,
        Page::Playlists => c.playlists.renaming || c.playlists.confirming_delete,
        Page::QuickPlay | Page::Settings => false,
    }
}

fn drop_unsaved_edits(state: &mut AppState<'_>) {
    let c = &mut *state.client;
    match c.page {
        Page::Server => {
            let cfg = &state.daemon.config;
            c.server_state.base_url.clone_from(&cfg.base_url);
            c.server_state.username.clone_from(&cfg.username);
            c.server_state.password = cfg.password.clone();
            c.server_state.status = None;
        }
        Page::Library => c.artists.filter_active = false,
        Page::Queue => {
            c.queue_state.naming_playlist = false;
            c.queue_state.playlist_name.clear();
        }
        Page::Playlists => {
            c.playlists.renaming = false;
            c.playlists.rename_buf.clear();
            c.playlists.confirming_delete = false;
        }
        Page::QuickPlay | Page::Settings => {}
    }
}

/// What a key bound on every page does; `None` leaves the key to the page.
fn global_route(state: &mut AppState<'_>, act: Action) -> Option<Route> {
    let client = &mut *state.client;
    let page = match act {
        // Digits mirror F1-F6 by default: many terminals and multiplexers
        // swallow function keys. Text inputs are routed before this, so digits still type there.
        Action::PageLibrary => Page::Library,
        Action::PageQueue => Page::Queue,
        Action::PageQuickPlay => Page::QuickPlay,
        Action::PagePlaylists => Page::Playlists,
        Action::PageServer => Page::Server,
        Action::PageSettings => Page::Settings,
        Action::Quit => {
            quit(state);
            return Some(Route::Done);
        }
        // The lyrics view hides the page, so its song is the one on screen: the playing song.
        Action::RateSelected if !client.lyrics.open => {
            client.rating_target = Some(RatingTarget::Selected);
            client.notify("Rate selected song: 0-5 (0 clears)");
            return Some(Route::Done);
        }
        Action::RatePlaying | Action::RateSelected => {
            client.rating_target = Some(RatingTarget::Playing);
            client.notify("Rate playing song: 0-5 (0 clears)");
            return Some(Route::Done);
        }
        _ => return playback_route(state, act),
    };
    client.switch_page(page);
    Some(Route::Done)
}

fn quit(state: &mut AppState<'_>) {
    let client = &mut *state.client;
    if client.page == Page::Library && !client.artists.filter.is_empty() {
        // Results showing but box not capturing: q backs out to the
        // tree. An active box routes q to the filter above (types q).
        client.artists.exit_search();
    } else if client.backend == Backend::Daemon {
        // A separate daemon outlives the TUI, so ask whether to stop it.
        client.quit_prompt = true;
    } else {
        client.request_quit();
    }
}

fn playback_route(state: &mut AppState<'_>, act: Action) -> Option<Route> {
    let client = &mut *state.client;
    let route = match act {
        Action::Pause => Route::Send(DaemonRequest::TogglePause),
        Action::Next => Route::Send(DaemonRequest::Next),
        Action::Prev => Route::Send(DaemonRequest::Previous),
        // Volume: the plain actions step 1 %, the _5 actions step 5 %.
        Action::VolumeDown => volume_route(state, -1),
        Action::VolumeUp => volume_route(state, 1),
        Action::VolumeDown5 => volume_route(state, -5),
        Action::VolumeUp5 => volume_route(state, 5),
        Action::StarPlaying => {
            // A playing station has no server-side star; the request would be rejected silently.
            let song = state.daemon.now_playing.song.as_ref();
            let id = song.filter(|s| !s.is_radio()).map(|s| s.id.clone());
            id.map_or(Route::Done, |id| {
                Route::SendSlow(DaemonRequest::ToggleStarSong(id))
            })
        }
        Action::ShuffleLibrary => {
            client.notify("Shuffling library...");
            client.next_play();
            Route::SendSlow(DaemonRequest::ShuffleLibrary)
        }
        Action::RandomAlbum => {
            client.notify("Picking a random album...");
            client.next_play();
            Route::SendSlow(DaemonRequest::PlayRandomAlbum)
        }
        Action::Repeat => {
            let old = client.settings_state.repeat_mode;
            let new = old.cycle();
            client.settings_state.repeat_mode = new;
            client.notify(format!("Repeat: {}", new.label()));
            Route::Repeat { old, new }
        }
        Action::Refresh if state.daemon.config.base_url.is_empty() => {
            client.notify_error("No server configured: nothing to refresh");
            Route::Done
        }
        Action::Refresh => {
            client.notify("Refreshing...");
            Route::Refresh
        }
        _ => return None,
    };
    Some(route)
}

fn volume_route(state: &AppState<'_>, step: i32) -> Route {
    Route::Volume((i32::from(state.daemon.config.volume) + step).clamp(0, 100))
}
