//! Playback control: pause/resume, seek, skip, advance, preload, stop, volume.

use std::sync::Arc;

use tracing::{debug, error, info, warn};

use crate::daemon::core::{DaemonCore, PlayMode};
use crate::error::Error;
use crate::ipc::protocol::DaemonEvent;
use crate::subsonic::models::Child;
use crate::subsonic::stream_check::{self, StreamProblem};

/// ID and stream URL of the song that follows `current_pos` without a gap, if one can.
fn next_preload(
    state: &crate::daemon::state::DaemonState,
    client: Option<&crate::subsonic::SubsonicClient>,
    current_pos: usize,
) -> Option<(String, String)> {
    // A live radio stream never EOFs, so there is no gapless boundary to prepare:
    // it would only hold a second connection open.
    let current = state.queue.get(current_pos).filter(|s| !s.is_radio())?;
    let target = state
        .config
        .repeat_mode
        .next_auto(current_pos, state.queue.len())?;
    let next = state.queue.get(target).filter(|s| !s.is_radio())?;
    // Gapless keeps the old output format, so the re-pin would
    // re-clock mid-music; let it load paused behind the settle.
    if current.needs_rate_switch_to(next) {
        debug!("preload skip: next track needs a sample-rate switch");
        return None;
    }
    let url = client?.stream_url_for(next).ok()?;
    Some((next.id.clone(), url))
}

impl DaemonCore {
    /// Toggle pause by current state: `Playing` pauses, `Paused` resumes, `Stopped` with a queued position starts playback. Delegates so the `PipeWire` pin release/re-apply lives in one place per direction.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    pub async fn toggle_pause(self: &Arc<Self>) -> Result<(), Error> {
        use crate::daemon::state::PlaybackState;
        let (playback_state, queue_pos) = {
            let state = self.state.read().await;
            (state.now_playing.state, state.queue_position)
        };
        match playback_state {
            PlaybackState::Playing => self.pause_playback().await,
            PlaybackState::Paused => self.resume_playback().await,
            PlaybackState::Stopped => match queue_pos {
                Some(pos) => self.play_queue_position(pos, PlayMode::Direct).await,
                None => Ok(()),
            },
        }
    }

    /// Pause playback. Stops mpv so it disconnects its `PipeWire` stream and
    /// releases the force-rate pin, so the audio device follows other apps
    /// (e.g. a browser) while paused. The playhead is kept in
    /// `now_playing.position`; resume re-pins the known rate then reloads and
    /// seeks back. Commits `Paused` before the stop so the idle tick (gated on
    /// `is_playing`) cannot read the stop as a track-end and auto-advance.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    pub async fn pause_playback(self: &Arc<Self>) -> Result<(), Error> {
        use crate::daemon::state::PlaybackState;
        let was_playing = {
            let mut state = self.state.write().await;
            if state.now_playing.state == PlaybackState::Playing {
                state.now_playing.state = PlaybackState::Paused;
                true
            } else {
                false
            }
        };
        if !was_playing {
            return Ok(());
        }
        {
            let mut mpv = self.mpv.lock().await;
            if let Err(e) = mpv.stop().await {
                error!("Failed to stop mpv on pause: {}", e);
            }
        }
        self.emit_now_playing().await;
        self.release_pipewire_rate().await;
        Ok(())
    }

    /// Resume from pause by reloading the current track and seeking back to the saved position (mpv was stopped on pause to free the audio device). Before audio, compares the device's current rate to the track's known rate; if they differ it switches and waits the settle delay so the re-clock finishes in silence, never in the music. From `Stopped` with a queued position, starts that track from the top.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub async fn resume_playback(self: &Arc<Self>) -> Result<(), Error> {
        use crate::daemon::state::PlaybackState;
        let (playback_state, queue_pos, resume_at, known_rate, settle_ms) = {
            let state = self.state.read().await;
            (
                state.now_playing.state,
                state.queue_position,
                state.now_playing.position,
                state.now_playing.sample_rate,
                state.config.rate_switch_delay_ms,
            )
        };
        if playback_state != PlaybackState::Paused && playback_state != PlaybackState::Stopped {
            return Ok(());
        }
        let Some(pos) = queue_pos else {
            return Ok(());
        };
        // A live station cannot be resumed at an offset: rejoin the stream live.
        let resuming_radio = {
            let state = self.state.read().await;
            state.queue.get(pos).is_some_and(Child::is_radio)
        };
        let start_at = if playback_state == PlaybackState::Paused && !resuming_radio {
            resume_at
        } else {
            0.0
        };
        // Pause released the pin: if the device no longer matches the track's
        // rate, switch and wait the settle so the re-clock lands in silence.
        if playback_state == PlaybackState::Paused {
            if let Some(rate) = known_rate {
                let switched = {
                    let mut pw = self.pipewire.lock().await;
                    if pw.get_current_rate() == Some(rate) {
                        false
                    } else {
                        if let Err(e) = pw.set_rate(rate).await {
                            warn!("Failed to re-pin rate on resume: {}", e);
                        }
                        true
                    }
                };
                if switched {
                    tokio::time::sleep(std::time::Duration::from_millis(u64::from(settle_ms)))
                        .await;
                }
            }
        }
        self.play_queue_position_at(pos, PlayMode::Direct, start_at)
            .await?;
        Ok(())
    }

    /// Manual skip. Ignores `repeat=One` (user wants to move).
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    pub async fn next_track(self: &Arc<Self>) -> Result<(), Error> {
        let (queue_len, current_pos, auto_continue, repeat) = {
            let state = self.state.read().await;
            (
                state.queue.len(),
                state.queue_position,
                state.config.auto_continue,
                state.config.repeat_mode,
            )
        };
        if queue_len == 0 {
            return Ok(());
        }
        let next_pos: Option<usize> =
            current_pos.map_or(Some(0), |p| repeat.next_manual(p, queue_len));
        if let Some(p) = next_pos {
            return self.play_queue_position(p, PlayMode::Direct).await;
        }
        if auto_continue && self.extend_with_random_and_play().await? {
            return Ok(());
        }
        self.finish_at_queue_end().await;
        Ok(())
    }

    /// Auto-end advance. Honours `repeat=One` and `repeat=All`.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    pub async fn advance_auto(self: &Arc<Self>) -> Result<(), Error> {
        let (queue_len, current_pos, auto_continue, repeat) = {
            let state = self.state.read().await;
            (
                state.queue.len(),
                state.queue_position,
                state.config.auto_continue,
                state.config.repeat_mode,
            )
        };
        if queue_len == 0 {
            return Ok(());
        }
        let next_pos: Option<usize> =
            current_pos.map_or(Some(0), |p| repeat.next_auto(p, queue_len));
        if let Some(p) = next_pos {
            return self.play_queue_position(p, PlayMode::Direct).await;
        }
        if auto_continue && self.extend_with_random_and_play().await? {
            return Ok(());
        }
        self.finish_at_queue_end().await;
        Ok(())
    }

    /// Auto-advance for the end of the track at `ended_pos`. The end-of-file
    /// listener and the idle tick can both report one track end; whichever
    /// runs second finds the queue already moved and does nothing.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    pub async fn advance_auto_after(
        self: &Arc<Self>,
        ended_pos: Option<usize>,
    ) -> Result<(), Error> {
        if self.state.read().await.queue_position != ended_pos {
            debug!("auto-advance for {ended_pos:?} already handled");
            return Ok(());
        }
        self.advance_auto().await
    }

    /// Restarts current track if more than 3s in, else goes back one.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    pub async fn prev_track(self: &Arc<Self>) -> Result<(), Error> {
        let (queue_len, current_pos, position, repeat) = {
            let state = self.state.read().await;
            (
                state.queue.len(),
                state.queue_position,
                state.now_playing.position,
                state.config.repeat_mode,
            )
        };
        if queue_len == 0 {
            return Ok(());
        }
        if position < 3.0 {
            if let Some(pos) = current_pos {
                if pos > 0 {
                    return self.play_queue_position(pos - 1, PlayMode::Direct).await;
                }
                if let Some(wrap_to) = repeat.prev_wrap(queue_len) {
                    return self.play_queue_position(wrap_to, PlayMode::Direct).await;
                }
            }
            let mut mpv = self.mpv.lock().await;
            if let Err(e) = mpv.seek(0.0).await {
                error!("Failed to restart track: {}", e);
            } else {
                drop(mpv);
                let mut state = self.state.write().await;
                state.now_playing.position = 0.0;
            }
            return Ok(());
        }
        let mut mpv = self.mpv.lock().await;
        if let Err(e) = mpv.seek(0.0).await {
            error!("Failed to restart track: {}", e);
        } else {
            drop(mpv);
            let mut state = self.state.write().await;
            state.now_playing.position = 0.0;
        }
        Ok(())
    }

    /// Load and play the queue entry at `pos` from the start; drives the `PipeWire` rate switch.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    pub async fn play_queue_position(
        self: &Arc<Self>,
        pos: usize,
        mode: PlayMode,
    ) -> Result<(), Error> {
        self.play_queue_position_at(pos, mode, 0.0).await
    }

    /// Load and play the queue entry at `pos`, beginning at `start_at` seconds; commits `now_playing.position` to `start_at` so resume reflects the playhead before the first tick. mpv decodes from the offset (no post-load seek to race).
    ///
    /// # Errors
    ///
    /// Returns an error if the play dispatch to mpv fails.
    pub async fn play_queue_position_at(
        self: &Arc<Self>,
        pos: usize,
        mode: PlayMode,
        start_at: f64,
    ) -> Result<(), Error> {
        let Some(client) = self.subsonic.read().await.clone() else {
            return Ok(());
        };

        let (song, stream_url) = {
            let mut state = self.state.write().await;
            match self.commit_play_state_in_lock(&mut state, &client, pos) {
                Ok(v) => v,
                Err(()) => return Ok(()),
            }
        };

        let mode = mode.for_entry(&song);
        info!(
            "Playing: {} (queue pos {}) mode={:?} start={}",
            song.title, pos, mode, start_at
        );

        self.dispatch_play(stream_url, pos, mode, start_at).await?;
        if start_at > 0.0 {
            let mut state = self.state.write().await;
            state.now_playing.position = start_at;
        }
        self.emit_now_playing().await;
        self.emit_queue().await;
        Ok(())
    }

    /// Repeat-aware: loads current for One, wraps for All, no-ops at the end for Off.
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub async fn preload_next_track(self: &Arc<Self>, current_pos: usize) {
        let gen = self.loadfile_gen.load(std::sync::atomic::Ordering::Acquire);
        let state = self.state.read().await;
        if state.queue_position != Some(current_pos) {
            debug!("preload skip: queue position moved off {current_pos}");
            return;
        }
        let client = self.subsonic.read().await.clone();
        let Some(next) = next_preload(&state, client.as_ref(), current_pos) else {
            return;
        };
        let mut mpv = self.mpv.lock().await;
        // A newer loadfile (concurrent play or a tick advance) superseded this
        // preload's current track; skip so a stale next never lands in slot 1.
        if self.loadfile_gen.load(std::sync::atomic::Ordering::Acquire) != gen {
            debug!("preload superseded by a newer load; skipping append");
            return;
        }
        self.append_preload(&mut mpv, next).await;
    }

    async fn append_preload(
        &self,
        mpv: &mut crate::audio::mpv::MpvController,
        (id, url): (String, String),
    ) {
        // Single-flight: append a next track only when the current track is the lone playlist entry; the mpv lock serializes racing preloads so a double-append (count 3) cannot desync the gapless advance.
        match mpv.get_playlist_count().await {
            Ok(1) => {}
            Ok(c) => {
                debug!("preload skip: playlist count {c} != 1 (next already loaded or idle)");
                return;
            }
            Err(e) => {
                debug!("preload skip: playlist count query failed: {e}");
                return;
            }
        }
        if let Err(e) = mpv.loadfile_append(&url).await {
            debug!("Failed to pre-load next track: {}", e);
        } else {
            debug!("Preload appended next track; playlist count now 2");
            *self
                .preloaded
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(id);
        }
    }

    /// Re-align mpv's preloaded next track with the current queue after a queue mutation, so a gapless advance plays the queue's next track and not a stale preload. No-op unless actively `Playing`; drops mpv's slot-1 preload and re-preloads the repeat-aware next.
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub async fn resync_gapless_preload(self: &Arc<Self>) {
        use crate::daemon::state::PlaybackState;
        if self.state.read().await.now_playing.state == PlaybackState::Playing {
            self.replace_preload().await;
        }
    }

    /// Drop mpv's preloaded next and preload the current auto-advance target.
    /// Holds the state lock until mpv has the new entry (lock order: state, then
    /// mpv), so a track change cannot slip in between.
    /// Once mpv plays entry 1 the gapless boundary is already crossed: entry 1
    /// is the playing track, and the tick's gapless advance re-preloads.
    pub(super) async fn replace_preload(self: &Arc<Self>) {
        let state = self.state.read().await;
        let Some(pos) = state.queue_position else {
            return;
        };
        let client = self.subsonic.read().await.clone();
        let next = next_preload(&state, client.as_ref(), pos);
        let mut mpv = self.mpv.lock().await;
        if let Ok(Some(playing)) = mpv.get_playlist_pos().await {
            if playing != 0 {
                debug!("preload resync skipped: mpv already plays entry {playing}");
                return;
            }
        }
        if let Ok(count) = mpv.get_playlist_count().await {
            if count > 1 {
                if let Err(e) = mpv.playlist_remove(1).await {
                    warn!("Could not drop the old preload: {e}");
                    return;
                }
            }
        }
        if let Some(next) = next {
            self.append_preload(&mut mpv, next).await;
        }
        drop(state);
    }

    /// End-of-queue stop: halt mpv, mark `Stopped`, emit, and release the `PipeWire` pin so the idle daemon stops holding the device at the last track's rate.
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    async fn finish_at_queue_end(self: &Arc<Self>) {
        use crate::daemon::state::PlaybackState;
        info!("Reached end of queue");
        {
            let mut mpv = self.mpv.lock().await;
            let _ = mpv.stop().await;
        }
        {
            let mut state = self.state.write().await;
            state.now_playing.state = PlaybackState::Stopped;
            state.now_playing.position = 0.0;
        }
        self.emit_now_playing().await;
        self.release_pipewire_rate().await;
    }

    /// Stop playback, unload the track, and broadcast the state change.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    pub async fn stop_playback(self: &Arc<Self>) -> Result<(), Error> {
        use crate::daemon::state::PlaybackState;
        {
            let mut mpv = self.mpv.lock().await;
            if let Err(e) = mpv.stop().await {
                error!("Failed to stop: {}", e);
            }
        }
        let mut state = self.state.write().await;
        state.now_playing.state = PlaybackState::Stopped;
        state.now_playing.song = None;
        state.now_playing.position = 0.0;
        state.now_playing.duration = 0.0;
        state.now_playing.sample_rate = None;
        state.now_playing.bit_depth = None;
        state.now_playing.format = None;
        state.now_playing.channels = None;
        state.queue.clear();
        state.queue_position = None;
        drop(state);
        self.emit_now_playing().await;
        self.emit_queue().await;
        self.release_pipewire_rate().await;
        Ok(())
    }

    /// MPRIS / Stop-button semantics: halt playback but keep the queue and current selection intact so Play can resume the same track.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    pub async fn stop_keep_queue(self: &Arc<Self>) -> Result<(), Error> {
        use crate::daemon::state::PlaybackState;
        {
            let mut mpv = self.mpv.lock().await;
            if let Err(e) = mpv.stop().await {
                error!("Failed to stop: {}", e);
            }
        }
        {
            let mut state = self.state.write().await;
            state.now_playing.state = PlaybackState::Stopped;
            state.now_playing.position = 0.0;
        }
        self.emit_now_playing().await;
        self.release_pipewire_rate().await;
        Ok(())
    }

    /// Tell the user why `song` cannot play. A problem that blocks every song
    /// (credentials, permission, rate limit, no connection) also stops
    /// playback with the queue kept: moving on would send the server one
    /// refused request per queued song. A station's refusal never stops
    /// playback, because it says nothing about the Subsonic account.
    pub(super) async fn report_stream_problem(
        self: &Arc<Self>,
        song: &Child,
        problem: &StreamProblem,
    ) {
        let stop = problem.every_song && !song.is_radio();
        warn!("Cannot play {}: {}", song.title, problem.summary);
        let mut message = format!("Cannot play \"{}\": {}.", song.title, problem.summary);
        // Stop before the message, so a client that reacts to it reads the stopped state.
        if stop {
            if let Err(e) = self.stop_keep_queue().await {
                error!("Failed to stop after a refused stream: {}", e);
            }
            message.push_str(" Playback stopped.");
        }
        self.emit(DaemonEvent::Notification {
            message,
            is_error: true,
        });
    }

    /// mpv could not open `song`: ask the server for the same stream once and
    /// report a refusal or no answer. Audio in the reply means the fault is not
    /// on the server side, so no refusal is reported.
    pub(super) async fn explain_failed_load(
        self: &Arc<Self>,
        song: Child,
        file_error: Option<String>,
    ) {
        let Some(client) = self.subsonic.read().await.clone() else {
            return;
        };
        let url = match client.stream_url_for(&song) {
            Ok(u) => u,
            Err(e) => {
                warn!("Cannot rebuild the stream URL of {}: {}", song.title, e);
                return;
            }
        };
        if let Err(problem) = stream_check::probe_stream(&url).await {
            self.report_stream_problem(&song, &problem).await;
        } else {
            warn!(
                "mpv could not play {} ({}); the server sends audio for it",
                song.title,
                file_error.as_deref().unwrap_or("no detail")
            );
        }
    }

    /// Stop mpv without touching the queue.
    pub async fn halt_keep_queue(self: &Arc<Self>) {
        use crate::daemon::state::PlaybackState;
        {
            let mut mpv = self.mpv.lock().await;
            if let Err(e) = mpv.stop().await {
                error!("Failed to stop: {}", e);
            }
        }
        {
            let mut state = self.state.write().await;
            state.now_playing.state = PlaybackState::Stopped;
            state.now_playing.song = None;
            state.now_playing.position = 0.0;
            state.now_playing.duration = 0.0;
            state.now_playing.sample_rate = None;
            state.now_playing.bit_depth = None;
            state.now_playing.format = None;
            state.now_playing.channels = None;
        }
        self.emit_now_playing().await;
        self.release_pipewire_rate().await;
    }

    /// Seek to an absolute position in seconds.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub async fn seek(self: &Arc<Self>, pos: f64) -> Result<(), Error> {
        let mut mpv = self.mpv.lock().await;
        if let Err(e) = mpv.seek(pos).await {
            warn!("Seek failed: {}", e);
            return Ok(());
        }
        drop(mpv);
        let mut state = self.state.write().await;
        state.now_playing.position = pos;
        Ok(())
    }

    /// Seek by a signed offset in seconds.
    ///
    /// # Errors
    /// Returns an `Error` if mpv control or a server request fails.
    // significant_drop_tightening: tokio guard held to scope; not tightened (early-drop is borrow-blocked, spans a trailing await, or saves nothing before return).
    #[allow(clippy::significant_drop_tightening)]
    pub async fn seek_relative(self: &Arc<Self>, offset: f64) -> Result<(), Error> {
        let mut mpv = self.mpv.lock().await;
        let _ = mpv.seek_relative(offset).await;
        Ok(())
    }

    /// Set the playback volume as a percentage, clamped to 0-100: applied
    /// to mpv, persisted as `Volume` in the config and broadcast as
    /// `VolumeChanged`.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config fails.
    pub async fn set_volume(self: &Arc<Self>, vol: i32) -> Result<(), Error> {
        // i32 -> u8 after clamp(0, 100) always fits.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let vol = vol.clamp(0, 100) as u8;
        let _ = self.mpv.lock().await.set_volume(i32::from(vol)).await;
        // mpv already plays at this volume, so it stands even when the save fails.
        let saved = {
            let mut state = self.state.write().await;
            let old = state.config.clone();
            state.config.volume = vol;
            state
                .config
                .save_changes(&old, &["Volume"])
                .map_err(Error::Config)
        };
        self.emit(DaemonEvent::VolumeChanged(vol));
        saved
    }

    /// Push the configured `Volume` into a freshly started mpv, which
    /// otherwise comes up at 100 %.
    pub async fn restore_volume(self: &Arc<Self>) {
        let vol = self.state.read().await.config.volume;
        let _ = self.mpv.lock().await.set_volume(i32::from(vol)).await;
    }
}
