# Ferrosonic

A terminal Subsonic music client written in Rust: bit-perfect audio, gapless playback, and full desktop integration.

It is a ground-up Rust rewrite of [Termsonic](https://git.sixfoisneuf.fr/termsonic/about/) (a Go client by [SixFoisNeuf](https://www.sixfoisneuf.fr/posts/termsonic-a-terminal-client-for-subsonic/)), adding PipeWire sample-rate switching, MPRIS2 controls, themes, and mouse support.

## Features

### Audio

- **Bit-perfect output** - PipeWire switches the system sample rate to match the source (44.1, 48, 96, 192 kHz and others) and releases it on pause, stop and exit.
- **Gapless playback** - the next track is pre-buffered into mpv before the current one ends.
- **Quality readout** - live sample rate, bit depth, codec, and channel layout.
- **Visualizer** - built-in cava pane with theme-matched gradient colors.

### Library and queue

- **Tree browser** - expandable artist/album view, with a flat album-list toggle (`v`).
- **Unified search** - `/` runs one server-side `search3` across artists, albums, and songs together.
- **Multi-library** - on multi-folder servers, `f` scopes the tree, album list, random songs, and search to one music folder; remembered across restarts.
- **Quick Play** - jump straight into your Starred songs, a fresh Random roll, or the server's internet Radio stations, no browsing.
- **Stars** - favourite tracks with `n` (playing) or `m` (highlighted); shown with a star everywhere.
- **Shuffle and repeat** - shuffle any artist, album, or the whole library; cycle repeat Off/One/All with `r`.
- **Queue** - add, remove, reorder, shuffle, and clear history; persists across daemon restarts; save as a server playlist with `s`.
- **Playlists** - browse, play, and fully edit server playlists (rename, delete, add/remove/reorder songs).
- **Multi-disc albums** - correct disc and track numbering.

### Desktop integration

- **Persistent playback** - an optional background daemon keeps music playing after you close the terminal. [Details below](#persistent-playback).
- **MPRIS2** - full media-key control (play, pause, stop, next, previous, seek) with push-style `PropertiesChanged` updates.
- **Notifications** - track-change desktop notifications with cover art, fired daemon-side so they appear with the TUI closed (mako, dunst, GNOME, KDE).
- **Scrobbling** - reports plays via classic `scrobble` plus the OpenSubsonic `reportPlayback` extension when the server advertises it (Last.fm / ListenBrainz when linked server-side).

### Interface

- **13 themes** - Default, Monokai, Dracula, Nord, Gruvbox, Catppuccin, Solarized, Tokyo Night, Rosé Pine, Everforest, Kanagawa, One Dark, Ayu Dark; plus custom TOML themes in `~/.config/ferrosonic/themes/`.
- **Cover art** - kitty / iTerm2 / sixel image protocols, with a chafa-enhanced half-block fallback.
- **Mouse support** - clickable tabs, buttons, lists, and progress-bar seeking.
- **Keyboard-driven** - Vim-style `j`/`k` alongside arrow keys.

## Screenshots

![Ferrosonic](docs/screenshots/ferrosonic.png)

## Installation

### Dependencies

Ferrosonic requires the following at runtime:

| Dependency | Purpose | Required |
|---|---|---|
| **mpv** | Audio playback engine (via JSON IPC). 0.38+ recommended; older versions run a playback compatibility path (ferrosonic detects the version and warns). | Yes |
| **PipeWire** | Automatic sample rate switching for bit-perfect audio | Recommended |
| **WirePlumber** | PipeWire session manager | Recommended |
| **D-Bus** | MPRIS2 desktop media controls | Recommended |
| **cava** | Audio visualizer | Optional |
| **chafa** | Higher-fidelity cover-art half-blocks (sextants / braille / dithering). Loaded via `dlopen` at runtime; if absent, ferrosonic falls back to primitive `▀▄` half-blocks. | Optional |

### Quick Install

Supports Arch, Fedora, and Debian/Ubuntu. Installs runtime dependencies, downloads the latest precompiled binary, and installs to `/usr/local/bin/`:

```bash
curl -sSf https://raw.githubusercontent.com/jaidaken/ferrosonic/master/install.sh | sh
```

The install drops a single `ferrosonic` binary into `/usr/local/bin/`. It runs as the TUI by default and re-launches itself in the background as the daemon when persistent playback is enabled.

### Cargo

```bash
cargo install ferrosonic-tui
```

The crate is named `ferrosonic-tui`; the installed binary is `ferrosonic`. The `ferrosonic` crate on crates.io is a different project (the ferrosonic-ng fork), with its own versions and bug tracker.

### Build from Source

If you prefer to build from source, you'll also need: Rust toolchain, pkg-config, OpenSSL dev headers, and D-Bus dev headers. Then:

```bash
git clone https://github.com/jaidaken/ferrosonic.git
cd ferrosonic
cargo build --release
sudo cp target/release/ferrosonic /usr/local/bin/
```

## Usage

```bash
# Run with default config (~/.config/ferrosonic/config.toml)
ferrosonic

# Run with a custom config file
ferrosonic -c /path/to/config.toml

# Enable verbose/debug logging
ferrosonic -v

# Force single-process mode (skip the daemon connect/auto-spawn)
ferrosonic --standalone
```

### Persistent playback

By default, `ferrosonic` connects to a background daemon and auto-spawns one (the same binary re-exec'd with the internal `--daemon` flag) if it isn't running. Music then keeps playing when you close the terminal. Reopen `ferrosonic` and you'll see the same queue at the same position.

Turn it off in Settings (`F6 → Daemon: Off`) for a single-process mode where music stops when the TUI exits. Or use `--standalone` for a one-off launch without changing the config.

For users who want the daemon at login time, a systemd user unit is shipped under [`contrib/ferrosonicd.service`](contrib/ferrosonicd.service):

```bash
mkdir -p ~/.config/systemd/user
cp contrib/ferrosonicd.service ~/.config/systemd/user/
systemctl --user enable --now ferrosonicd.service
```

## Configuration

Configuration is stored at `~/.config/ferrosonic/config.toml`. You can edit it manually or configure the server connection through the application's Server page (F5). When you enter your password on the Server page, ferrosonic saves it to your operating system's keychain by default and keeps it out of `config.toml`; see [Where your password is stored](#where-your-password-is-stored).

```toml
BaseURL = "https://your-subsonic-server.com"
Username = "your-username"
Password = "your-password"
Theme = "Default"
Daemon = true
Cava = false
CavaSize = 40
CavaAxes = false
CavaColors = "Auto"
ConfigVersion = 1
AutoContinue = false
RepeatMode = "Off"
CoverArt = false
CoverArtSize = 16
Scrobble = true
Notifications = true
QueueFilterEnabled = true
QueueFilter = ["rating <= 1", "genre = Podcast"]
ReplayGain = "Off"
ReplayGainPreamp = 0
```

| Field | Description |
|---|---|
| `BaseURL` | URL of your Subsonic-compatible server (Navidrome, Airsonic, Gonic, etc.) |
| `Username` | Your server username |
| `Password` | Your server password. Used inline only as a last resort; the Server page prefers the OS keychain. |
| `PasswordKeyring` | Set to `true` automatically when the password lives in the OS keychain; no plaintext is then written to the config. See below. |
| `PasswordFile` | Optional path to a file containing the password (overrides `Password` and the keychain) |
| `PasswordEval` | Optional command whose output is the password, so no secret sits in the config. Overrides `PasswordFile`, the keychain, and `Password`; the `FERROSONIC_PASSWORD` env var still wins. See below. |
| `Theme` | Color theme name (e.g. `Default`, `Catppuccin`, `Tokyo Night`) |
| `Daemon` | `true` (default) auto-spawns the background daemon; `false` runs single-process |
| `Cava` | Enable the cava visualizer pane |
| `CavaSize` | Cava pane height percentage (10-80, step 5) |
| `CavaAxes` | `true` draws a frequency axis under the bars and a level axis on the left (default `false`). The level axis is relative to the loudest bar, not dB: cava reports a normalised height. Axes force mono bars that rise from the bottom. |
| `CavaColors` | `"Auto"` (default) uses the colors in your cava config if it sets any, else the theme; `"Theme"` or `"Cava"` pins one of them |
| Other `Cava...` keys | Overrides for your cava config. See [Visualizer](#visualizer) |
| `ConfigVersion` | Written by ferrosonic; keep it at `1`. Without it, `CavaBands = 0`, `CavaLowFreq = 10` and `CavaHighFreq = 18000` count as old defaults, not as overrides |
| `AutoContinue` | Fetch fresh random songs and keep playing when the queue ends |
| `RepeatMode` | Queue repeat: `"Off"`, `"One"`, or `"All"` |
| `CoverArt` | Show cover art in the now-playing section (kitty / iTerm2 / sixel terminals) |
| `CoverArtSize` | Cover art pane width in columns (default 16) |
| `Scrobble` | Report plays to the server, default `true` (classic `scrobble` + OpenSubsonic `reportPlayback`) |
| `Notifications` | Desktop track-change notifications with cover art, default `true` |
| `QueueFilter` | List of exclusion rules, default none. See [Queue filter](#queue-filter) |
| `QueueFilterEnabled` | Master switch for `QueueFilter` (Settings, Queue Filter), default `true`; the rules stay in the file when off |
| `ReplayGain` | Loudness normalisation from the file's ReplayGain tags: `"Off"` (default, bit-perfect), `"Track"` or `"Album"`. Changes apply at once. Clipping stays prevented. |
| `ReplayGainPreamp` | Extra gain in dB on top of ReplayGain (-15 to 15, default 0) |

### Visualizer

The visualizer uses your own cava config (`~/.config/cava/config`, or under `$XDG_CONFIG_HOME`), so your framerate, input, smoothing, equalizer and cava theme apply. ferrosonic never writes to that file. It re-reads the file each time cava starts, for example when you toggle the visualizer.

An option you change in Settings overrides the same cava option and is saved in `config.toml`. The others keep following your cava config, or the default below if that does not set them. To drop an override, press `Delete` or `Backspace` on its row in Settings, or delete its key from the file.

| Key | Values | Default |
|---|---|---|
| `CavaBands` | `0` fills the width, or 8-256 | `0` |
| `CavaLowFreq` | 10-500 Hz | `10` |
| `CavaHighFreq` | 2000-24000 Hz, at most half the input sample rate | `18000` |
| `CavaBarWidth` | `0` sizes bars to the width, or 1-8 columns | `0` |
| `CavaBarSpacing` | 0-4 columns | `0` |
| `CavaOrientation` | `"Bottom"`, `"Top"`, `"Left"`, `"Right"`, `"Horizontal"`, `"Vertical"` (the last two split from the centre) | `"Horizontal"` |
| `CavaStereo` | `true` / `false` | `false` |
| `CavaReverse` | `true` / `false` | `false` |
| `CavaFramerate` | 15-144 | `60` |
| `CavaAutosens` | `true` / `false` | `true` |
| `CavaSensitivity` | 10-500 percent | `100` |
| `CavaNoiseReduction` | 0 (fast) to 100 (smooth) | `11` |
| `CavaMonstercat` | `true` / `false` | `false` |
| `CavaWaves` | `true` / `false` | `false` |

ferrosonic always sets cava's output method and turns off its `xaxis`. If cava refuses your config, a notification shows the reason and cava runs without it until you change the file or switch the visualizer on again.

### Queue filter

`QueueFilter` lists rules; a song that matches any rule is left out when you add many songs at once (an album, a playlist, shuffle, random, auto-continue). One rule per string:

| Rule | Matches |
|---|---|
| `rating = 2`, `rating <= 1` | rated exactly 2 stars, or 1 star at most. Unrated songs never match. |
| `artist = Name` | artist equals Name, ignoring case |
| `genre = Name` | genre equals Name, ignoring case |
| `year = 1990-1999`, `year = 1985` | release year in the range (both ends included) |
| `duration < 30`, `duration > 600` | shorter or longer than that many seconds |

A rule ferrosonic cannot parse is logged as a warning at start and skipped. A song with no value for the field (no genre, no year) never matches. Songs you pick one at a time (a single track, or Enter on one track in a list) still play. The notification line says how many songs were skipped.

Logs are written to `~/.config/ferrosonic/ferrosonic.log` (TUI) and `~/.config/ferrosonic/ferrosonicd.log` (daemon). The queue is persisted to `~/.config/ferrosonic/queue.json` so it survives daemon restarts.

### Where your password is stored

When you enter your password on the Server page (F5), ferrosonic stores it in your operating system's keychain (Secret Service / GNOME Keyring / KWallet on Linux, Keychain on macOS) and writes only a `PasswordKeyring = true` marker to `config.toml`, never the plaintext. Any password already sitting inline migrates to the keychain the next time you save. This is the default and needs no setup.

On a machine with no usable keychain (a headless box, or no unlocked Secret Service), ferrosonic falls back to writing the password inline to `config.toml`, which is created with owner-only (`0600`) permissions, and the Server page tells you this happened. For headless or scripted setups, prefer `PasswordEval` below.

At startup the password is resolved in this order, first hit wins:

1. `FERROSONIC_PASSWORD` environment variable
2. `PasswordEval` command
3. `PasswordFile` path
4. OS keychain (when `PasswordKeyring = true`)
5. inline `Password`

If a higher-priority source is configured but fails (command errors, file unreadable, keychain unreachable), ferrosonic clears the password and authentication fails cleanly rather than falling back to a stale credential.

### Keeping the password out of the config (`PasswordEval`)

`PasswordEval` runs a command and uses its first line of output as the password, so no secret is stored in `config.toml`. It works with whatever secret tooling you already use (`pass`, `gpg`, `sops`, `secret-tool`, a keyring CLI, and so on). Two forms:

```toml
# String, run via the shell (env vars, ~, and pipes work):
PasswordEval = "pass show navidrome"

# Array, executed directly with no shell (env vars and ~ still expand):
PasswordEval = ["sops", "-d", "~/secrets/navidrome.txt"]
```

It is resolved at startup. Because the background daemon has no terminal, **the command must be non-interactive**: use an agent-backed source (`gpg-agent` or `pass` with the key already unlocked, `sops`, `secret-tool`) rather than anything that pops a passphrase prompt. The command runs with stdin closed and is killed if it does not return within 30 seconds; on any failure ferrosonic clears the password and authentication fails cleanly rather than falling back to a stale credential. The password is never passed as a command argument or environment variable, so it cannot leak through the process table.

## Keyboard Shortcuts

### Global

| Key | Action |
|---|---|
| `q` | Quit |
| `p` / `Space` | Toggle play/pause |
| `l` | Next track |
| `h` | Previous track |
| `n` | Star/unstar currently-playing song |
| `r` | Cycle repeat mode (Off → One → All) |
| `-` / `+` | Volume −1 % / +1 % (numpad works too; `=` is `+` without Shift) |
| `[` / `]` | Volume −5 % / +5 % |
| `N` | Rate the playing song: the next key `0` to `5` sets the rating (`0` clears, any other key cancels) |
| `*` | Rate the highlighted song: the next key `0` to `5` sets the rating (`0` clears, any other key cancels) |
| `y` | Show or hide the lyrics view for the playing song (synced lyrics follow playback; `Esc` closes, `Up` / `Down` / `j` / `k`, `PageUp` / `PageDown`, `Home` / `End` and the wheel scroll plain lyrics) |
| `Shift+T` | Shuffle the entire library and play |
| `Shift+A` | Replace the queue with one random album and play it |
| `Ctrl+R` | Refresh data from server |
| `F1` / `1` | Library page |
| `F2` / `2` | Queue page |
| `F3` / `3` | Quick Play page |
| `F4` / `4` | Playlists page |
| `F5` / `5` | Server configuration page |
| `F6` / `6` | Settings page |

### Library Page (F1)

| Key | Action |
|---|---|
| `/` | Unified search: typing fires one server-side `search3` across artists, albums, and songs |
| `Enter` | Lock the filter in (keeps results, exits input mode) |
| `Esc` | Clear filter and search results |
| `Up` / `k` | Move selection up |
| `Down` / `j` | Move selection down |
| `Left` / `Right` | Switch focus between tree and song list |
| `Enter` | Expand/collapse artist, or play album/song |
| `Backspace` | Return to tree from song list |
| `e` | Add selected item to end of queue |
| `i` | Add selected item as next in queue |
| `t` | Shuffle play all songs by the selected artist or album |
| `m` | Star/unstar highlighted song (songs pane focus only) |
| `v` | Toggle the left pane between the artist tree and the flat album list |
| `f` | Cycle the active library / music folder (All, then each folder); shown in the pane title |

### Queue Page (F2)

| Key | Action |
|---|---|
| `Up` / `k` | Move selection up |
| `Down` / `j` | Move selection down |
| `Enter` | Play selected song |
| `d` | Remove selected song from queue (advances to next if removing current) |
| `J` (Shift+J) | Move selected song down |
| `K` (Shift+K) | Move selected song up |
| `t` | Shuffle queue (current song stays in place) |
| `c` | Clear played history (remove songs before current) |
| `s` | Save the current queue as a server-side playlist |
| `m` | Star/unstar highlighted song |

### Quick Play Page (F3)

| Key | Action |
|---|---|
| `Tab` | Switch focus between song options and song list |
| `Left` / `Right` | Switch focus between options pane and song list |
| `Up` / `k` | Move selection up (navigate options or songs) |
| `Down` / `j` | Move selection down (navigate options or songs) |
| `Enter` | Play selected song (queues all visible songs and starts from selection) |
| `m` | Star/unstar highlighted song |

The Quick Play page has three modes selectable from the options pane: **Starred** (shows your starred/favourited songs from the server), **Random** (a fresh 500-song roll from the library on each visit), and **Radio** (the internet radio stations configured on the server, e.g. Navidrome's *Radios* page). A station plays as a live stream: the now-playing bar shows `● LIVE` with elapsed time, stream bitrate and download speed instead of a progress bar; no star/playlist actions, never scrobbled.

### Playlists Page (F4)

| Key | Action |
|---|---|
| `Tab` / `Left` / `Right` | Switch focus between playlists and songs |
| `Up` / `k` | Move selection up |
| `Down` / `j` | Move selection down |
| `Enter` | Load playlist songs or play selected song |
| `e` | Add selected item to end of queue |
| `i` | Add selected song as next in queue |
| `t` | Shuffle play all songs in selected playlist |
| `m` | Star/unstar highlighted song (songs pane focus only) |
| `R` | Rename the selected playlist (playlists pane) |
| `D` | Delete the selected playlist, with a confirmation prompt (playlists pane) |
| `d` | Remove the highlighted song from the playlist (songs pane) |
| `J` / `K` | Move the highlighted song down / up to reorder (songs pane) |
| `a` | Add the highlighted song to another playlist via a picker (songs pane) |

Reordering replaces the server playlist's contents in one request, since the
Subsonic API has no in-place move. The `a` add-to-playlist picker is also
available from the Library, Queue, and Quick Play song panes.

### Server Page (F5)

| Key | Action |
|---|---|
| `Tab` | Move between fields |
| `Enter` | Test connection or Save configuration |
| `Backspace` | Delete character in text field |

F-keys still switch pages from the Server page; any unsaved edits are discarded on the way out.

### Settings Page (F6)

| Key | Action |
|---|---|
| `Up` / `Down` | Move between settings |
| `Left` | Previous option |
| `Right` / `Enter` | Next option |
| `Enter` / `Left` on a heading | Open or close / close the section |

The settings sit in collapsible sections; Visualizer starts closed. They include theme selection, the cava visualizer and its [options](#visualizer), cover art toggle + size, repeat mode, auto-continue, scrobbling, ReplayGain mode and preamp, the queue filter switch, desktop notifications, and the daemon-mode preference. Changes are saved automatically. The daemon-mode toggle takes effect on the next launch.

### Page Up, Page Down, Home, End

On every scrollable list (Library tree, album list and song pane, Queue, Quick Play, Playlists, Settings, and the Server fields) `PageUp` / `PageDown` move the selection by the visible height of the list and `Home` / `End` jump to the first / last row. The selection stops at both ends.

### Custom Shortcuts

Every action has a stable name and can be rebound in a `[keys]` table of `config.toml`. Put the table after all other settings, because TOML ends a table only at the next table header. A value is one key string or a list of key strings. A rebound action loses its default keys.

```toml
[keys]
next = "n"
pause = ["p", "space", "ctrl+p"]
refresh = "f9"
```

Key strings: a single character (`l`, `T`, `/`), or a name (`enter`, `esc`, `tab`, `space`, `backspace`, `delete`, `insert`, `home`, `end`, `pageup`, `pagedown`, `up`, `down`, `left`, `right`, `f1` to `f24`), optionally with `ctrl+`, `alt+` or `shift+` in front (`shift+t` equals `T`). A terminal cannot tell `ctrl+r` from `ctrl+shift+r`.

An unknown action name, a key string that does not parse, or a value that is not a string or a list of strings is logged as a warning at start and the default stays. When two actions claim one key on the same page, an explicit `[keys]` entry beats a default, and between two entries the action listed earlier in the table below wins; the other action logs a warning and drops that key. An explicit entry left with no key falls back to its default keys. The footer hints and the Settings help line show the active keys. Keys typed into text fields (search box, Server fields, rename and playlist-name boxes) are never actions, and the `y` / `n` / `Esc` answers of the quit and delete prompts are fixed.

| Action | Default keys | Where |
|---|---|---|
| `quit` | `q` | every page |
| `page_library` | `1` `F1` | every page |
| `page_queue` | `2` `F2` | every page |
| `page_quickplay` | `3` `F3` | every page |
| `page_playlists` | `4` `F4` | every page |
| `page_server` | `5` `F5` | every page |
| `page_settings` | `6` `F6` | every page |
| `pause` | `p` `Space` | every page |
| `volume_down` | `-` | every page |
| `volume_up` | `+` `=` | every page |
| `volume_down_5` | `[` | every page |
| `volume_up_5` | `]` | every page |
| `next` | `l` | every page |
| `prev` | `h` | every page |
| `star_playing` | `n` | every page |
| `shuffle_library` | `T` | every page |
| `random_album` | `A` | every page |
| `repeat` | `r` | every page |
| `refresh` | `ctrl+r` | every page |
| `rate_playing` | `N` | every page (the digit after it is fixed `0` to `5`) |
| `rate_selected` | `*` | every page (the digit after it is fixed `0` to `5`) |
| `lyrics` | `y` | every page |
| `lyrics_close` | `Esc` | open lyrics view |
| `up` | `Up` `k` | Library, Queue, Quick Play, Playlists, Settings, open lyrics view |
| `down` | `Down` `j` | Library, Queue, Quick Play, Playlists, Settings, open lyrics view |
| `page_up` | `PageUp` | every list, Server fields, Settings rows, open lyrics view |
| `page_down` | `PageDown` | every list, Server fields, Settings rows, open lyrics view |
| `home` | `Home` | every list, Server fields, Settings rows, open lyrics view |
| `end` | `End` | every list, Server fields, Settings rows, open lyrics view |
| `activate` | `Enter` | Library, Queue, Quick Play, Playlists, Server |
| `focus_next` | `Tab` | Library, Quick Play, Playlists, Server |
| `focus_left` | `Left` | Library, Quick Play, Playlists |
| `focus_right` | `Right` | Library, Quick Play, Playlists |
| `back` | `Backspace` | Library |
| `search` | `/` | Library |
| `exit_search` | `Esc` | Library |
| `view_toggle` | `v` | Library |
| `folder_cycle` | `f` | Library |
| `sort` | `s` | Library |
| `enqueue` | `e` | Library, Playlists |
| `play_next` | `i` | Library, Playlists |
| `shuffle` | `t` | Library, Queue, Playlists |
| `star_selected` | `m` | Library, Queue, Quick Play, Playlists |
| `add_to_playlist` | `a` | Library, Queue, Quick Play, Playlists |
| `remove` | `d` | Queue, Playlists |
| `move_down` | `J` | Queue, Playlists |
| `move_up` | `K` | Queue, Playlists |
| `save_playlist` | `s` | Queue |
| `clear_history` | `c` | Queue |
| `rename_playlist` | `R` | Playlists |
| `delete_playlist` | `D` | Playlists |
| `setting_decrease` | `Left` | Settings |
| `setting_increase` | `Right` `Enter` | Settings |
| `setting_reset` | `Delete` `Backspace` | Settings (visualizer options) |
| `server_prev_field` | `Up` | Server |
| `server_next_field` | `Down` | Server |

## Mouse Support

- Click page tabs in the header to switch pages
- Click playback control buttons (Previous, Play, Pause, Stop, Next) in the header
- Click items in lists to select them
- Click the progress bar in the Now Playing widget to seek

## Audio Features

### Bit-Perfect Playback

Ferrosonic uses PipeWire's `pw-metadata` to automatically switch the system sample rate to match the source material. When a track at 96kHz starts playing, PipeWire is instructed to output at 96kHz, avoiding unnecessary resampling. The rate is released again on pause, stop and exit.

### Gapless Playback

The next track in the queue is pre-loaded into MPV's internal playlist before the current track finishes, allowing seamless transitions with no gap or click between songs.

### Now Playing Display

The Now Playing widget shows:
- Artist, album, and track title
- Audio quality: format/codec, bit depth, sample rate, and channel layout
- Visual progress bar with elapsed/total time

## Themes
Ferrosonic ships multiple built-in themes, as well as support for custom themes. Here are two examples:
<!-- A file in docs/ should be added with every built-in theme to show them off fully, these are just examples -->

| Nord | Gruvbox |
|---|---|
| <img src="docs/screenshots/nord_theme.avif" alt="Nord theme" width="640" height="327" /> | <img src="docs/screenshots/gruvbox_theme.avif" alt="Gruvbox theme" width="640" height="327" /> |

To know more about themes, **visit the [themes documentation](docs/themes.md)**.

## Compatible Servers

Ferrosonic works with any server implementing the Subsonic API, including:

- [Navidrome](https://www.navidrome.org/)
- [Airsonic](https://airsonic.github.io/)
- [Airsonic-Advanced](https://github.com/airsonic-advanced/airsonic-advanced)
- [Gonic](https://github.com/sentriz/gonic)
- [Supysonic](https://github.com/spl0k/supysonic)

## Testing

The full test suite uses `cargo-nextest` for parallel execution and
`wiremock` / a fake-mpv harness for integration tests against the daemon,
audio stack, and Subsonic client without spawning real services. One
optional smoke test runs against real `mpv` to catch protocol drift.

```bash
# Run everything (fast).
cargo nextest run --all-targets

# Or vanilla cargo if you don't have nextest installed.
cargo test --all-targets

# Coverage report (HTML + summary).
cargo install cargo-llvm-cov
cargo llvm-cov --all-features --workspace --html
```

CI runs fmt, clippy, the full test suite (with real `mpv` installed),
and a coverage report on every push and pull request. Coverage is
reported as a warning, not a hard gate.

## Acknowledgements

Ferrosonic is inspired by [Termsonic](https://git.sixfoisneuf.fr/termsonic/about/) by SixFoisNeuf, a terminal Subsonic client written in Go. Ferrosonic builds on that concept with a Rust implementation, bit-perfect audio via PipeWire, and additional features.
