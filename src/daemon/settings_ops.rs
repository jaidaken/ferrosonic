//! Settings + server-config setters; broadcast `ConfigChanged` on commit.

use crate::config::Switch;
use std::sync::Arc;

use tracing::{error, warn};

use crate::config::Config;
use crate::daemon::core::DaemonCore;
use crate::error::Error;
use crate::ipc::protocol::{DaemonEvent, PasswordStorage};
use crate::secret_store::{KeyStoreError, KeyStoreResult};
use crate::subsonic::SubsonicClient;

/// Run a keychain call off the async workers: it can wait for the user to unlock it.
async fn keychain<T: Send + 'static>(
    op: impl FnOnce() -> KeyStoreResult<T> + Send + 'static,
) -> KeyStoreResult<T> {
    tokio::task::spawn_blocking(op)
        .await
        .unwrap_or_else(|e| Err(KeyStoreError::Backend(e.to_string())))
}

/// Undo a keychain write whose config save failed.
async fn restore_keychain(old: Config, base_url: String, username: String) {
    let key_changed = old.base_url != base_url || old.username != username;
    let undone = if key_changed || !old.password_keyring {
        keychain(move || crate::secret_store::delete(&base_url, &username)).await
    } else if old.env_shadowed_password.is_some() {
        // The previous entry was never read, so it cannot be put back.
        warn!("The keychain now holds the new password, but the config was not saved");
        return;
    } else {
        keychain(move || crate::secret_store::store(&base_url, &username, &old.password)).await
    };
    if let Err(e) = undone {
        warn!("Could not undo the keychain change: {e}");
    }
}

/// What a `PasswordFile` holds now; `None` when it does not exist.
fn read_password_file(path: &str) -> std::io::Result<Option<zeroize::Zeroizing<Vec<u8>>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(zeroize::Zeroizing::new(bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Undo a `PasswordFile` write whose config save failed.
fn restore_password_file(path: &str, previous: Option<&[u8]>) {
    let undone = previous.map_or_else(
        || std::fs::remove_file(path),
        |bytes| crate::io_util::atomic_write_bytes_private(std::path::Path::new(path), bytes),
    );
    if let Err(e) = undone {
        warn!("Could not undo the change to {path}: {e}");
    }
}

impl DaemonCore {
    /// Change the config and save it. A failed save leaves the running config as it was.
    pub(super) async fn commit_config(
        &self,
        change: impl FnOnce(&mut Config) + Send,
    ) -> Result<(), Error> {
        let mut state = self.state.write().await;
        let mut next = state.config.clone();
        change(&mut next);
        next.save_changes(&state.config, &[])
            .map_err(Error::Config)?;
        state.config = next;
        drop(state);
        Ok(())
    }

    /// Persist new credentials, swap in a fresh Subsonic client, refresh the
    /// library. The password is stored in priority: an existing `PasswordEval`
    /// or `PasswordFile` is honored, otherwise the OS keychain, falling back to
    /// an inline owner-only config write when no keychain is reachable. Returns
    /// where the password landed so the caller can inform the user.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn update_server_config(
        self: &Arc<Self>,
        base_url: &str,
        username: &str,
        password: &crate::secret::Secret,
    ) -> Result<PasswordStorage, Error> {
        // Built first: a URL the client rejects must not reach the config.
        let mut new_client =
            SubsonicClient::with_http(self.http.clone(), base_url, username, password)
                .map_err(Error::Subsonic)?;

        let _apply = self.apply_lock.lock().await;
        let old = self.state.read().await.config.clone();
        let key_changed = old.base_url != base_url || old.username != username;
        // The typed password replaces the inline one; only the inline store keeps it in the config.
        let mut inline = crate::secret::Secret::new();
        let mut env_shadowed = None;
        let mut keyring = false;
        let mut file_before = None;
        let password_file = old
            .password_file
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(Config::expand_tilde);
        let storage = if old.env_shadowed_password.is_some() && *password == old.password {
            // Only the URL or user changed: the environment still owns the password.
            env_shadowed.clone_from(&old.env_shadowed_password);
            keyring = old.password_keyring;
            PasswordStorage::Environment
        } else if old.password_eval.is_some() {
            // The command owns the secret; never persist the typed password.
            PasswordStorage::PasswordEval
        } else if let Some(path) = &password_file {
            file_before = read_password_file(path).map_err(Error::Io)?;
            if let Err(e) = crate::config::write_password_file_atomic(path, password) {
                error!("Failed to write password to {}: {}", path, e);
                return Err(Error::Io(e));
            }
            PasswordStorage::PasswordFile
        } else {
            let (url, user, secret) =
                (base_url.to_string(), username.to_string(), password.clone());
            match keychain(move || crate::secret_store::store(&url, &user, &secret)).await {
                Ok(()) => {
                    keyring = true;
                    PasswordStorage::Keyring
                }
                Err(e) => {
                    warn!("OS keychain unavailable ({e}); writing the password inline to the owner-only config file");
                    inline = password.clone();
                    PasswordStorage::Inline
                }
            }
        };
        // The form the user just saved wins over a hand edit of the same keys.
        let form: &[&str] = if storage == PasswordStorage::Environment {
            &["BaseURL", "Username"]
        } else {
            &["BaseURL", "Username", "Password", "PasswordKeyring"]
        };
        // Read again: another setting may have changed while the keychain waited.
        let mut state = self.state.write().await;
        let mut next = state.config.clone();
        next.base_url = base_url.to_string();
        next.username = username.to_string();
        next.password_keyring = keyring;
        next.env_shadowed_password = env_shadowed;
        next.password = inline;
        let saved = next.save_changes(&state.config, form);
        if saved.is_ok() {
            next.password = password.clone();
            state.config = next;
        }
        let music_folder_id = state.config.music_folder_id;
        drop(state);
        if let Err(e) = saved {
            match (storage, &password_file) {
                (PasswordStorage::Keyring, _) => {
                    restore_keychain(old, base_url.to_string(), username.to_string()).await;
                }
                (PasswordStorage::PasswordFile, Some(path)) => {
                    restore_password_file(path, file_before.as_ref().map(|b| b.as_slice()));
                }
                _ => {}
            }
            return Err(Error::Config(e));
        }

        // Drop an orphaned entry when the credential left the keychain or its key changed.
        if old.password_keyring
            && storage != PasswordStorage::Environment
            && (storage != PasswordStorage::Keyring || key_changed)
        {
            if let Err(e) =
                keychain(move || crate::secret_store::delete(&old.base_url, &old.username)).await
            {
                warn!("Could not remove the previous keychain entry: {e}");
            }
        }

        new_client.set_music_folder(music_folder_id);
        {
            // R4: bump gen before installing client, both under subsonic write so refreshes serialize.
            let mut slot = self.subsonic.write().await;
            self.config_gen
                .fetch_add(1, std::sync::atomic::Ordering::Release);
            slot.replace(new_client);
        }

        // The album and track caches hold the previous server's library.
        self.refresh_library().await;
        self.spawn_refresh_scrobble_capability();

        self.emit_config_changed().await;
        Ok(storage)
    }

    /// Persist the scrobble toggle and broadcast the config change.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_scrobble(self: &Arc<Self>, on: bool) -> Result<(), Error> {
        self.commit_config(|c| c.scrobble = Switch::from(on))
            .await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Persist the desktop-notifications toggle and broadcast the config change.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_notifications(self: &Arc<Self>, on: bool) -> Result<(), Error> {
        self.commit_config(|c| c.notifications = Switch::from(on))
            .await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Persist the queue-filter on/off switch and broadcast the config change.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config fails.
    pub async fn set_queue_filter_enabled(self: &Arc<Self>, on: bool) -> Result<(), Error> {
        self.commit_config(|c| c.queue_filter_enabled = Switch::from(on))
            .await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Probe credentials without persisting; returns (ok, message).
    pub async fn test_server_connection(
        self: &Arc<Self>,
        base_url: &str,
        username: &str,
        password: &crate::secret::Secret,
    ) -> (bool, String) {
        match SubsonicClient::with_http(self.http.clone(), base_url, username, password) {
            Ok(client) => match client.ping().await {
                Ok(()) => (true, "Connection OK".to_string()),
                Err(e) => (false, format!("Connection failed: {e}")),
            },
            Err(e) => (false, format!("Invalid URL: {e}")),
        }
    }

    /// Persist the theme choice and broadcast the config change.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_theme(self: &Arc<Self>, name: &str) -> Result<(), Error> {
        self.commit_config(|c| c.theme = name.to_string()).await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Persist the cava on/off toggle and broadcast the config change.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_cava_enabled(self: &Arc<Self>, on: bool) -> Result<(), Error> {
        self.commit_config(|c| c.cava = Switch::from(on)).await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Takes effect on the next TUI launch.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_daemon_enabled(self: &Arc<Self>, on: bool) -> Result<(), Error> {
        self.commit_config(|c| c.daemon = Switch::from(on)).await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Persist the auto-continue toggle and broadcast the config change.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_auto_continue(self: &Arc<Self>, on: bool) -> Result<(), Error> {
        self.commit_config(|c| c.auto_continue = Switch::from(on))
            .await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Re-preloads the new auto-advance target so gapless picks up the mode change at the next track boundary.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_repeat_mode(
        self: &Arc<Self>,
        mode: crate::config::RepeatMode,
    ) -> Result<(), Error> {
        self.commit_config(|c| c.repeat_mode = mode).await?;
        self.emit(DaemonEvent::RepeatModeChanged(mode));
        self.emit_config_changed().await;
        self.replace_preload().await;
        Ok(())
    }

    /// Persist the cover art toggle and broadcast the config change.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_cover_art_enabled(self: &Arc<Self>, on: bool) -> Result<(), Error> {
        self.commit_config(|c| c.cover_art = Switch::from(on))
            .await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Persist the cover art size, clamped to 8-24 rows.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_cover_art_size(self: &Arc<Self>, size: u8) -> Result<(), Error> {
        let clamped = size.clamp(8, 24);
        self.commit_config(|c| c.cover_art_size = clamped).await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Persist the replay gain mode and preamp (clamped to -15..=15 dB), apply
    /// them to the running mpv, and broadcast the config change.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config fails.
    pub async fn set_replay_gain(
        self: &Arc<Self>,
        mode: crate::config::ReplayGainMode,
        preamp_db: i8,
    ) -> Result<(), Error> {
        let preamp = crate::config::clamp_replay_gain_preamp(preamp_db);
        let _apply = self.apply_lock.lock().await;
        self.commit_config(|c| {
            c.replay_gain = mode;
            c.replay_gain_preamp = preamp;
        })
        .await?;
        if let Err(e) = self.mpv.lock().await.set_replay_gain(mode, preamp).await {
            warn!("Could not apply ReplayGain to mpv: {e}");
        }
        self.emit_config_changed().await;
        Ok(())
    }

    /// Persist the visualiser overrides, clamped to the supported ranges.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_cava_view(
        self: &Arc<Self>,
        view: crate::cava_view::CavaView,
    ) -> Result<(), Error> {
        let view = view.clamped();
        self.commit_config(|c| c.cava_overrides = view).await?;
        self.emit_config_changed().await;
        Ok(())
    }

    /// Persist the cava size, clamped to 10-80 rows.
    ///
    /// # Errors
    /// Returns an `Error` if persisting the config or a follow-up server request fails.
    pub async fn set_cava_size(self: &Arc<Self>, size: u8) -> Result<(), Error> {
        let clamped = size.clamp(10, 80);
        self.commit_config(|c| c.cava_size = clamped).await?;
        self.emit_config_changed().await;
        Ok(())
    }
}
