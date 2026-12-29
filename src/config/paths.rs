use std::path::PathBuf;

/// Honors `FERROSONIC_CONFIG_DIR` for tests; XDG otherwise.
#[must_use]
pub fn config_dir() -> Option<PathBuf> {
    if let Some(override_path) = std::env::var_os("FERROSONIC_CONFIG_DIR") {
        return Some(PathBuf::from(override_path));
    }
    dirs::config_dir().map(|p| p.join("ferrosonic"))
}

/// File named with `--config`; set once at start.
static CONFIG_FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Use `path` as the config file of this process and of a daemon it starts.
///
/// # Errors
/// Returns an error if `path` cannot be resolved to an existing file.
pub fn set_config_file(path: &std::path::Path) -> std::io::Result<()> {
    CONFIG_FILE
        .set(path.canonicalize()?)
        .map_err(|_| std::io::Error::other("the config file is already set"))
}

/// The file set with `set_config_file`, if any.
#[must_use]
pub fn chosen_config_file() -> Option<PathBuf> {
    CONFIG_FILE.get().cloned()
}

/// Path of the config file: the one chosen with `--config`, else `config.toml`
/// under the XDG config dir.
#[must_use]
pub fn config_file() -> Option<PathBuf> {
    if let Some(chosen) = CONFIG_FILE.get() {
        return Some(chosen.clone());
    }
    config_dir().map(|p| p.join("config.toml"))
}

/// Path of the user themes directory.
#[must_use]
pub fn themes_dir() -> Option<PathBuf> {
    config_dir().map(|p| p.join("themes"))
}

/// Path of the daemon log file.
#[must_use]
pub fn log_file() -> Option<PathBuf> {
    config_dir().map(|p| p.join("ferrosonic.log"))
}

/// Path of the mpv IPC socket under the runtime dir.
#[must_use]
pub fn mpv_socket_path() -> PathBuf {
    // Prefer $XDG_RUNTIME_DIR (per-user, mode 0700) when present;
    // otherwise UID-scope the /tmp path so two users on the same host
    // do not collide on the shared socket.
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR") {
        let rt = PathBuf::from(rt);
        if rt.exists() {
            return rt.join("ferrosonic-mpv.sock");
        }
    }
    let uid = unsafe { libc::getuid() };
    std::env::temp_dir().join(format!("ferrosonic-mpv-{uid}.sock"))
}

/// Path of the persisted queue snapshot.
#[must_use]
pub fn queue_file() -> Option<PathBuf> {
    config_dir().map(|p| p.join("queue.json"))
}

/// Create the config directory if missing and return it.
///
/// # Errors
/// Returns an error if the config directory cannot be created.
pub fn ensure_config_dir() -> std::io::Result<PathBuf> {
    let dir = config_dir().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "Could not determine config directory",
        )
    })?;

    if !dir.exists() {
        std::fs::create_dir_all(&dir)?;
    }

    Ok(dir)
}
