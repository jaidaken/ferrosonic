//! IPC protocol: length-prefixed JSON over a Unix socket.

use serde::{Deserialize, Serialize};

use crate::config::{Config, RepeatMode};
use crate::daemon::state::{DaemonState, NowPlaying};
use crate::secret::{deserialize_secret, serialize_revealed, Secret};
use crate::subsonic::models::{Album, Artist, Child, Lyrics, MusicFolder, Playlist, SearchResult3};

/// Client-to-daemon command sent over the IPC socket.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DaemonRequest {
    /// Pause playback.
    Pause,
    /// Resume paused playback.
    Resume,
    /// Toggle between playing and paused.
    TogglePause,
    /// Stop playback and unload the current track.
    Stop,
    /// Seek to an absolute position in seconds.
    Seek(f64),
    /// Seek relative to the current position, in seconds.
    SeekRelative(f64),
    /// Skip to the next queue entry.
    Next,
    /// Skip to the previous queue entry.
    Previous,
    /// Set playback volume as a percentage (0-100).
    SetVolume(i32),

    /// Add songs to the queue using the given placement mode.
    EnqueueSongs {
        /// Songs to enqueue, in order.
        songs: Vec<Child>,
        /// Where the songs land relative to the existing queue.
        mode: EnqueueMode,
    },
    /// Jump playback to the queue entry at this index.
    PlayQueueIndex(usize),
    /// Remove the queue entry at this index.
    RemoveFromQueue(usize),
    /// Empty the queue and stop playback.
    ClearQueue,
    /// Shuffle the unplayed remainder of the queue.
    ShuffleQueue,
    /// Replace the queue with the whole library, shuffled.
    ShuffleLibrary,
    /// Replace the queue with one random album and play it.
    PlayRandomAlbum,
    /// Move a queue entry from one index to another.
    MoveQueueItem {
        /// Index the entry currently occupies.
        from: usize,
        /// Index the entry moves to.
        to: usize,
    },
    /// Drain entries before `queue_position` (the played-history half).
    ClearQueueHistory,

    /// Re-fetch the starred-songs list from the server.
    RefreshStarred,
    /// Re-fetch the random-songs list from the server.
    RefreshRandom,
    /// Re-fetch the artist index from the server.
    RefreshArtists,
    /// Re-fetch the playlist list from the server.
    RefreshPlaylists,
    /// Re-fetch the internet radio station list from the server.
    RefreshRadioStations,
    /// Create a server-side playlist from an ordered list of song IDs.
    CreatePlaylist {
        /// Playlist name as typed by the user.
        name: String,
        /// Song IDs in queue order.
        song_ids: Vec<String>,
    },
    /// Rename a server-side playlist.
    RenamePlaylist {
        /// ID of the playlist to rename.
        id: String,
        /// New playlist name.
        name: String,
    },
    /// Delete a server-side playlist.
    DeletePlaylist {
        /// ID of the playlist to delete.
        id: String,
    },
    /// Append a song to the end of a server-side playlist.
    AddSongToPlaylist {
        /// ID of the target playlist.
        playlist_id: String,
        /// ID of the song to add.
        song_id: String,
    },
    /// Remove the song at this index from a server-side playlist.
    RemovePlaylistSong {
        /// ID of the target playlist.
        playlist_id: String,
        /// Zero-based index of the song to remove.
        index: usize,
    },
    /// Replace a playlist's songs with this exact ordered list (reorder).
    ReorderPlaylist {
        /// ID of the target playlist.
        playlist_id: String,
        /// Song IDs in the desired order.
        song_ids: Vec<String>,
    },
    /// Star or unstar the song with this ID.
    ToggleStarSong(String),
    /// Rate the song with this ID: 1 to 5, or 0 to clear.
    SetSongRating {
        /// ID of the song.
        id: String,
        /// New rating, 0 to 5.
        rating: u8,
    },
    /// Fetch the albums of the artist with this ID.
    LoadArtist(String),
    /// Fetch the entire album library for the flat album-list view.
    LoadAllAlbums,
    /// Fetch the songs of the album with this ID.
    LoadAlbum(String),
    /// Fetch the songs of the playlist with this ID.
    LoadPlaylist(String),
    /// Run a server-side search across artists, albums, and songs.
    Search {
        /// Search term.
        query: String,
        /// Maximum artists to return.
        artist_count: u32,
        /// Maximum albums to return.
        album_count: u32,
        /// Maximum songs to return.
        song_count: u32,
    },

    /// Persist new Subsonic server credentials and reconnect.
    UpdateServerConfig {
        /// Server base URL, scheme included.
        base_url: String,
        /// Subsonic account username.
        username: String,
        /// Subsonic account password.
        #[serde(
            serialize_with = "serialize_revealed",
            deserialize_with = "deserialize_secret"
        )]
        password: Secret,
    },
    /// Probe a server with these credentials without persisting them.
    TestServerConnection {
        /// Server base URL, scheme included.
        base_url: String,
        /// Subsonic account username.
        username: String,
        /// Subsonic account password.
        #[serde(
            serialize_with = "serialize_revealed",
            deserialize_with = "deserialize_secret"
        )]
        password: Secret,
    },
    /// Switch the UI theme by name and persist the choice.
    SetTheme(String),
    /// Enable or disable the cava visualizer.
    SetCavaEnabled(bool),
    /// Set the cava visualizer height in rows.
    SetCavaSize(u8),
    /// Set the replay gain mode and the preamp in dB (clamped to -15..=15).
    SetReplayGain {
        /// Which replay gain tag mpv applies.
        mode: crate::config::ReplayGainMode,
        /// Gain added on top of the replay gain adjustment, in dB.
        preamp_db: i8,
    },
    /// Set the visualiser band count, frequency range and axes.
    SetCavaView(crate::cava_view::CavaView),
    /// Takes effect on the next TUI launch; the running daemon is unaffected.
    SetDaemonEnabled(bool),
    /// Enable or disable auto-continue past the end of the queue.
    SetAutoContinue(bool),
    /// Enable or disable reporting plays to the server (scrobbling).
    SetScrobble(bool),
    /// Enable or disable desktop notifications on track change.
    SetNotifications(bool),
    /// Turn the configured queue filter rules on or off; the rules stay in the file.
    SetQueueFilterEnabled(bool),
    /// Select the library to browse (`None` = all libraries).
    SetMusicFolder(Option<i64>),
    /// Set the repeat mode and persist the choice.
    SetRepeatMode(RepeatMode),
    /// Enable or disable cover art rendering.
    SetCoverArtEnabled(bool),
    /// Set the cover art pane width in columns.
    SetCoverArtSize(u8),
    /// Fetch cover art bytes for an item, scaled to `size` pixels.
    FetchCoverArt {
        /// Cover art ID from the owning item.
        id: String,
        /// Requested edge length in pixels.
        size: u32,
    },

    /// Fetch the lyrics of a song; the artist and title serve servers without song-ID lookup.
    FetchLyrics {
        /// Song ID.
        id: String,
        /// Artist name for the legacy lookup.
        artist: String,
        /// Song title for the legacy lookup.
        title: String,
    },

    /// Register this connection for `DaemonEvent` broadcasts.
    Subscribe,
    /// Request a full `DaemonState` snapshot.
    Snapshot,
    /// Shut the daemon down.
    Shutdown,
    /// Liveness probe; answered with `Pong`.
    Ping,
}

/// Placement of newly enqueued songs relative to the existing queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EnqueueMode {
    /// Replace the queue, optionally starting playback at an index.
    Replace {
        /// Index to start playing from, or `None` to stay stopped.
        play_from: Option<usize>,
    },
    /// Replace the queue and play the song the user explicitly chose at this
    /// index. That song is never filtered; the rest of the list is.
    PlayPicked(usize),
    /// Append after the last queue entry.
    Append,
    /// Insert directly after this index.
    InsertAfter(usize),
}

/// Where a saved password was persisted, reported back so the TUI can tell
/// the user whether their credential reached the OS keychain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PasswordStorage {
    /// Stored in the OS keychain (Secret Service / macOS Keychain).
    Keyring,
    /// Written to the configured `PasswordFile`.
    PasswordFile,
    /// Provided by the configured `PasswordEval` command; not persisted here.
    PasswordEval,
    /// Supplied by `FERROSONIC_PASSWORD`; not persisted.
    Environment,
    /// No keychain available; written inline to the owner-only config file.
    Inline,
}

/// Daemon-to-client reply to a single `DaemonRequest`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DaemonResponse {
    /// Request succeeded with nothing to return.
    Ok,
    /// Request failed; the message is human-readable.
    Err(String),
    /// `UpdateServerConfig` succeeded; reports where the password was stored.
    ServerConfigSaved(PasswordStorage),
    /// Albums of a requested artist.
    ArtistAlbums(Vec<Album>),
    /// The entire album library for the flat album-list view.
    AllAlbums(Vec<Album>),
    /// Songs of a requested album.
    AlbumSongs(Vec<Child>),
    /// Songs of a requested playlist.
    PlaylistSongs(Vec<Child>),
    /// Outcome of `TestServerConnection`.
    ConnectionTestResult {
        /// Whether the probe reached and authenticated with the server.
        ok: bool,
        /// Human-readable probe outcome.
        message: String,
    },
    /// Number of history entries removed by `ClearQueueHistory`.
    HistoryCleared(usize),
    /// Full daemon state, boxed for frame-size economy.
    Snapshot(Box<DaemonState>),
    /// Results of a `Search` request.
    SearchResults(SearchResult3),
    /// Raw cover art image bytes.
    CoverArt(Vec<u8>),
    /// Lyrics of the requested song; `None` when the server has none.
    Lyrics(Option<Lyrics>),
    /// A refresh got no new data. A `Notification` event names the server error, if any.
    NotRefreshed,
    /// Reply to `Ping`.
    Pong,
}

/// Server-pushed state-change broadcast. Variants carry the new value
/// inline so subscribers update their mirror without a follow-up RPC.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DaemonEvent {
    /// Queue contents or playback position changed.
    QueueChanged {
        /// New queue contents, in order.
        queue: Vec<Child>,
        /// Index of the playing entry, if any.
        position: Option<usize>,
    },
    /// Song / playback state / sample rate change. Position-only ticks
    /// use `PositionTick` to avoid event spam.
    NowPlayingChanged(Box<NowPlaying>),
    /// Playback position update in seconds.
    PositionTick(f64),
    /// Codec / bitrate / network-speed update for the playing track. Separate
    /// from `NowPlayingChanged` because it can fire every tick while a file
    /// downloads and must not fan out to MPRIS.
    StreamStatsChanged {
        /// mpv codec name, e.g. `"flac"`.
        codec: Option<String>,
        /// Measured bitrate in kbit/s.
        bitrate_kbps: Option<u32>,
        /// Network read speed in bytes/s.
        download_bps: Option<u64>,
    },
    /// Playback volume changed (percent, 0-100). Separate from
    /// `NowPlayingChanged` so a held volume key never fans out to MPRIS.
    VolumeChanged(u8),
    /// New starred-songs list.
    StarredChanged(Vec<Child>),
    /// Star state of one song changed.
    SongStarChanged {
        /// ID of the affected song.
        id: String,
        /// New star state.
        starred: bool,
    },
    /// Rating of one song changed; `None` means cleared.
    SongRatingChanged {
        /// ID of the affected song.
        id: String,
        /// New rating, 1 to 5.
        rating: Option<u8>,
    },
    /// New random-songs list.
    RandomChanged(Vec<Child>),
    /// New internet radio station list (as synthetic `Child` entries).
    RadioStationsChanged(Vec<Child>),
    /// New artist index.
    ArtistsChanged(Vec<Artist>),
    /// Album list of one artist changed.
    AlbumsChanged {
        /// ID of the affected artist.
        artist_id: String,
        /// New album list.
        albums: Vec<Album>,
    },
    /// Song list of one album changed.
    AlbumSongsChanged {
        /// ID of the affected album.
        album_id: String,
        /// New song list.
        songs: Vec<Child>,
    },
    /// New playlist list.
    PlaylistsChanged(Vec<Playlist>),
    /// New music-folder (library) list.
    MusicFoldersChanged(Vec<MusicFolder>),
    /// Song list of one playlist changed.
    PlaylistSongsChanged {
        /// ID of the affected playlist.
        playlist_id: String,
        /// New song list.
        songs: Vec<Child>,
    },
    /// The server library changed: every album, album-track and playlist-track
    /// cache is void. Drop mirrors of them and reload what is on screen.
    LibraryInvalidated,
    /// User-facing notification for the TUI footer.
    Notification {
        /// Notification text.
        message: String,
        /// Whether to style the notification as an error.
        is_error: bool,
    },
    /// Repeat mode changed.
    RepeatModeChanged(RepeatMode),
    /// Persisted configuration changed. Boxed: `Config` is much larger than every other event.
    ConfigChanged(Box<Config>),
    /// Daemon is shutting down; subscribers should disconnect.
    Shutdown,
    /// Opt-in pull-style alternative to the bulk `ArtistsChanged` etc events.
    LibraryVersionChanged(u64),
}

/// Error surface of the IPC client and server transport.
#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    /// Daemon answered with `DaemonResponse::Err`.
    #[error("daemon error: {0}")]
    Daemon(String),
    /// Connection closed while a reply was pending.
    #[error("daemon disconnected")]
    Disconnected,
    /// The daemon is connected but does not answer.
    #[error("the daemon does not answer")]
    NoReply,
    /// Socket I/O failed.
    #[error("transport: {0}")]
    Transport(#[from] std::io::Error),
    /// JSON encode or decode failed.
    #[error("serialize: {0}")]
    Serialize(#[from] serde_json::Error),
}
