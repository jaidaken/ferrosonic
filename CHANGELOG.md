# Changelog

## [Unreleased]

## [0.8.1] - 2026-12-29

### Added

- **Your cava config now applies.** The visualizer reads
  `~/.config/cava/config`, so framerate, input, smoothing, equalizer, colors
  and cava themes carry over. Thanks to @Ghoelian (#40). Only the options you change in Settings
  override it; they are saved in `config.toml`, and your cava config is never
  written. If cava refuses the file, ferrosonic says why and runs cava
  without it.

- **More visualizer settings.** Colors, bar width, bar spacing, orientation,
  stereo, reverse, framerate, auto sensitivity, sensitivity, noise reduction,
  monstercat and waves. Each row names where its value comes from. `Delete`
  or `Backspace` drops your change, so the row follows your cava config again.

- **Collapsible Settings sections.** Enter on a heading opens or closes it.
  The cava settings moved to their own Visualizer section, closed at first.

### Fixed

- **`FERROSONIC_PASSWORD` no longer ends up in `config.toml`.** Any settings
  save wrote it there as plain text. If you use the variable, check the file
  for a `Password` line and remove it.

- **A failed request no longer closes the app.** Pause, next, previous, volume
  and the header buttons did that. Failures that were silent, such as a star,
  a queue add or a library refresh, now show an error too.

- **A setting whose save fails goes back to its old value**, on screen and in
  the daemon. A server URL that is not valid no longer changes the config.

- **Volume keys pressed in quick succession all count.** With a background
  daemon, a fast second press could repeat the first step.

- **`PasswordEval` commands that leave a background process** no longer hang the
  start. A `PasswordFile` that ends in `.tmp` is now written safely.

- **A hung daemon no longer freezes the app for good.** Requests fail with "the
  daemon does not answer" after about 15 seconds, and work again when it
  recovers. Restart the daemon after this update: an older one cannot answer
  the check while it does slow work.

- **Edits to `config.toml` survive a settings change.** Ferrosonic now writes
  only the keys that changed and keeps your comments. A file with a syntax
  error is left alone, and the save reports the error.

- **A repeat or queue change right at a track change** no longer shows or queues
  the wrong song.

- **The PipeWire sample rate no longer stays locked.** Ferrosonic released it
  to the value found at start, which could be an old lock. It now always
  releases its own lock, and never one that another program set.

- **"Data refreshed" appears only when the server sent the data.** A failed
  playlist or library-list load now shows an error too.

- **A syntax error in `config.toml` stops the start** and names the file and the
  line. Ferrosonic used to start with default settings, as if nothing was set up.

- **`--config FILE` works in full.** The background daemon uses the file, and
  settings are saved to it. If a daemon already runs with another file, the
  start stops and says so.

- **A server save no longer blocks playback control** while the keychain waits
  for you to unlock it. If the save fails, the `PasswordFile` gets its old
  content back.

- **Security: `zbus` 6.10 fixes RUSTSEC-2026-0724.** One malformed D-Bus message
  could cut media keys, notifications and the keychain off.

- **A slow music server no longer holds the keys.** After a quarter of a second,
  an album load, a connection test, a refresh or a star goes on in the
  background, and playback control works at once. A late answer never replaces
  what you opened or played after it.

- **"Remove song" and "move song" change the playlist on screen.** They used the
  highlighted playlist, so after you moved the highlight they could edit, or
  overwrite, a different playlist. A failed edit now shows an error and puts the
  song list back.

- **A song added to the open playlist shows in it.** The next "move song" used
  to save the old list and drop the new song.

- **A killed player no longer leaves the PipeWire sample rate locked.** The next
  start releases the lock, unless another program changed the rate since.

- **Refresh without a server says so** instead of "Refreshing..." with no result.

- **A failed load shows the server's reason.** "Album has no songs", "Loaded
  playlist (0 songs)" or an empty search result used to hide it.

- **Clicks and the mouse wheel work in the album list.** They acted on the
  hidden artist tree.

- **A client that disconnects no longer keeps an idle daemon alive.**

- **The visualizer stays on screen while you change its settings.** Each key
  press used to empty the pane for more than half a second. The old bars now
  stay until the new ones are ready.

- **A cava that stops later clears its pane** instead of leaving frozen bars.

### Changed

- **The visualizer can look different after this update** if you have a
  customised cava config. Set Cava Colors to Theme to keep the ferrosonic
  colors. `CavaBands`, `CavaLowFreq` and `CavaHighFreq` values equal to the old
  defaults are dropped from `config.toml` on the next save; other values stay.
  Restart a running daemon after the update, or it refuses to save the new
  settings.

- **Axes now draw bars from the bottom.** The level labels were wrong for the
  split layout that cava 1.0 draws.

- **Cargo package name is now `ferrosonic-tui`.** The `ferrosonic` name on
  crates.io belongs to the ferrosonic-ng fork, so this project publishes as
  `ferrosonic-tui`. The binary, the config directory and the library name stay
  `ferrosonic`.

## [0.8.0] - 2026-12-16

### Added

- **Song ratings.** `N` then 0-5 rates the playing song, `*` then 0-5 rates the
  highlighted song (0 clears, any other key cancels). With the lyrics view open,
  `*` rates the playing song, because the view hides the page. The rating shows as
  `4/5` after the duration in song lists, the queue and the now-playing title,
  and MPRIS publishes it as `xesam:userRating` (0.0 to 1.0, absent when
  unrated). It is sent to the server with `setRating`, so other clients see it.

- **Queue filter.** `QueueFilter` in `config.toml` lists exclusion rules
  (`rating <= 1`, `artist = X`, `genre = X`, `year = 1990-1999`,
  `duration < 30`, `duration > 600`). Songs matching any rule are left out of
  albums, playlists, shuffles, the random album and auto-continue; a song you pick on its own
  still plays. The notification line reports how many were skipped. Settings
  has a Queue Filter row to turn the rules off without deleting them
  (`QueueFilterEnabled`).

- **ReplayGain.** Settings has two new rows, "ReplayGain" (off / track /
  album, default off) and "ReplayGain Preamp" (-15 to +15 dB). They map to the
  config keys `ReplayGain` and `ReplayGainPreamp` and set mpv's
  `replaygain`, `replaygain-preamp` and `replaygain-clip`, at launch and
  live, so a change needs no restart and also reaches a running daemon.
  Clipping stays prevented: mpv lowers the gain so the tagged peak stays at or
  below full scale. ferrosonic streams the original file (`format=raw`), so
  mpv reads the ReplayGain tags from the stream itself. Any gain change
  leaves bit-perfect output, so it is off by default.

- **Visualiser bands, frequency range and axes (#35).** Four new Settings rows
  under Cava Size and four config keys: `CavaBands` (`Auto`, or 8 to 256 in
  steps of 8), `CavaLowFreq` (10 to 500 Hz), `CavaHighFreq` (2 to 24 kHz) and
  `CavaAxes`. With axes on, a frequency axis under the bars labels 20Hz to 20kHz
  at the band that holds each frequency on cava's log scale, and a level axis on
  the left reads 100%, 50% and 0%. Cava reports a normalised bar height, not dB,
  so the level axis is relative to the loudest bar and is not a decibel scale.
  Axes are off by default and the default band count and range are the old ones,
  so the visualiser looks as before until you change a row. A change restarts
  cava with the new config at once.

- **Lyrics view (#38).** `y` covers the page content with the lyrics of the
  playing song and `y` or `Esc` closes it. Synced lyrics highlight the
  current line and keep it centred as the song plays, honouring the
  server's offset; plain lyrics scroll with `j` / `k` / `PgUp` / `PgDn` /
  `Home` / `End` or the mouse wheel. The keys are the `lyrics`, `lyrics_close`,
  `up`, `down`, `page_up`, `page_down`, `home` and `end` actions, and the rating
  keys are the `rate_playing` and `rate_selected` actions, so `[keys]` rebinds
  them; Page Up and Page Down move by the visible height. On a server that advertises the
  `songLyrics` OpenSubsonic extension (Navidrome serves `.lrc` files next
  to the audio this way) ferrosonic asks `getLyricsBySongId`; other servers
  get the legacy `getLyrics` by artist and title. Lyrics load once per song
  while the view is open, off the UI thread, and the last 32 songs stay
  cached.

- **Random album key.** `Shift+A` picks one random album from the server
  (`getAlbumList2` type `random`, honouring the chosen library), replaces the
  queue with it and plays it from track 1.
- **Page Up, Page Down, Home and End on every scrollable list.** Library tree,
  album list and song pane, Queue, Quick Play, Playlists, Settings and the
  Server fields move by the visible height or jump to the first or last row,
  and stop at both ends.
- **Configurable shortcuts.** A `[keys]` table in `config.toml` maps action
  names to key strings, for example `next = "n"` or `pause = ["p", "ctrl+p"]`.
  Every global and per-page action has a stable name, and the defaults equal
  the old keys; F1 to F6 still switch pages with Shift, Ctrl or Alt held, unless
  that exact combination is bound. An unknown action or an unparsable key logs a
  warning at start and keeps the default. When two actions claim one key on one
  page, an explicit entry beats a default, and the action that loses logs a
  warning and drops that key. The footer hints and
  the Settings help line show the active keys. The README lists every action.

### Changed

- **All D-Bus code runs on zbus 6.** MPRIS (`mpris-server` 0.11), desktop
  notifications and the Linux keychain now share one zbus, driven by tokio.
  The Linux keychain talks to the Secret Service through the
  `secret-service` crate and uses the same item attributes as before, so a
  password saved by 0.7.1 is still found, replaced and deleted. macOS keeps
  the Keychain through `keyring-core`.

### Removed

- **The `console` build feature.** It pulled in `console-subscriber`, whose
  every release depends on an unmaintained crate.

### Fixed

- **Closing the terminal now ends ferrosonic.** When its terminal closed, the
  TUI stayed alive and used a full CPU core: crossterm reads the closed
  terminal in a loop that never returns, so the event loop never saw the
  SIGHUP quit. A quit from a signal, MPRIS, the daemon or a key now wakes the
  event loop at once. The exit no longer stops part way: a failed terminal
  restore used to print to the closed terminal, that print crashed, and the
  crash waited forever for the stuck input thread. Every restore step now runs,
  nothing prints to a closed terminal, and any crash still ends the process.
- **Tracks no longer skip after a server login lockout.** In daemon mode the
  MPRIS cover-art URL was signed in the TUI, which holds no password, so every
  desktop widget fetch was a failed login. Navidrome then locked the account
  for a short window and refused streams, and each refused track played 0 KB
  and skipped. MPRIS now publishes only the local cover file fetched through
  the daemon, and never a signed server URL.
- **New music shows up without a daemon restart.** The daemon kept every
  artist's album list and every album's track list for its whole life, and
  the TUI copied them on each start, so music added to an existing artist or
  album never appeared. Ctrl+R, a server switch and a library switch now drop
  those caches, and the daemon polls `getScanStatus` every 30 s and refreshes
  the library when a finished server scan changed it. Expanded artists and an
  open album list reload on their own, and a fetch that started before a
  reset no longer refills the cache with the old result. A refresh that
  fails is retried on the next poll, and a scan already running when the
  daemon starts refreshes the library when it finishes.
- **A song the server refuses now shows why.** A refused stream used to skip
  with no message: the pre-buffer saved the server's error document as the
  song, and a failed mpv load (skip, auto-advance, gapless preload) was
  ignored. Now the TUI shows `Cannot play "<title>": <reason>`, with the
  server's own message or the HTTP status. A refusal that blocks every song
  (wrong credentials, no permission, rate limit, server unreachable) also
  stops playback with the queue kept, so the queue does not run through one
  refused request per song.
- **A server that was down at start no longer loses `reportPlayback`.** The
  daemon asked the server for its OpenSubsonic extensions once at start. When
  that request failed (Wi-Fi not up yet, a refused login, a rate limit, a proxy
  or captive-portal page), it used the classic `scrobble` path until the next
  server change. Now only a server without the call (HTTP 404, or a Subsonic
  error 0, 30 or 70) counts as a plain Subsonic server; any other failure is
  retried, first after 1 s and then less often, up to every 5 minutes. A server
  change drops the previous server's answer at once. Lyrics use the same rule.
- **Server errors no longer print the auth token.** An HTTP error from the
  Subsonic client included the full request URL, with the username, token
  and salt, in the log and in notifications. The URL is now left out.

## [0.7.1] - 2026-09-24

### Fixed

- **No clipped track start on a sample-rate switch.** A track loads paused
  and waits `RateSwitchDelayMs` when the device must re-clock. The wait
  decision read the live pin, which the 50 ms fast probe or the 500 ms tick
  could already have moved to the new rate, so the wait was skipped and the
  first ~0.5 s played into the re-clock. The decision now uses the rate
  pinned when the load was issued.
- **Pre-buffer failures load paused too.** When the album pre-buffer failed
  (temp file, fetch, file open, 15 s stall, stream error) the fallback
  streamed the track unpaused with no rate settle. All five fallbacks now use
  the same paused load and settle as a normal play.
- **No gapless hand-off across sample rates.** mpv keeps the first track's
  output format for a gapless next track, then the rate pin re-clocked the
  device mid-music. The server's `samplingRate` (OpenSubsonic) now marks a
  cross-rate next track: it is not preloaded, the current track plays to its
  end, and the next loads paused behind the settle. Same-rate tracks, and
  servers that do not report `samplingRate`, stay gapless.
- **Songs play to their last second.** With no gapless preload (the next
  entry is a radio station, or the preload failed), the tick jumped to the
  next track with up to 2 s of music left. The track now plays out and the
  end-of-file handler advances at the real end.
- **A cancelled album download no longer plays over the new album.** When
  the first album's download failed or stalled after a second album was
  picked, its fallback loaded the first album on top. Every download failure
  now checks for cancellation first, and a disk write failure streams the
  track instead of skipping it.
- **Gapless preload follows queue edits.** On the last track with repeat All,
  moving the first queue item or clearing history left mpv holding a song
  that was no longer next (or no longer queued). Queue edits now compare the
  real next song before and after and re-preload when it changes.
- **Queue edits at a track change no longer cut the new track.** A move,
  shuffle or repeat change in the half second after a gapless change removed
  the entry mpv had just started. The resync now leaves a playing entry alone.
- **One track end advances one track.** The end-of-file handler and the idle
  tick could both advance for the same track end and skip a song.
- The quality row no longer shows the previous track's sample format and
  channel layout for a moment after a gapless change.

## [0.7.0] - 2026-09-23

### Security

- **rustls 0.23.45.** Bumped from 0.23.36 for RUSTSEC-2026-0285 (TLS 1.3
  handshake messages accepted across an encryption-level boundary).

### Fixed

- **No more content jump from the traffic field.** The now-playing info rows
  are centered, so any width change shifted them sideways every tick. The
  bitrate and download-speed fields are now fixed-width (speed shows `--`
  between mpv's read bursts instead of vanishing), for songs and radio alike.
- **Cover art request size follows the art box.** Instead of a fixed 512 px,
  the fetch asks for the art box's real pixel height (cell size × rows)
  rounded up to a 256 step, clamped to 512-1024 — sharper art on large fonts
  and HiDPI cells. Note: inside terminal multiplexers that don't pass the
  graphics-protocol query through, rendering still falls back to
  chafa/halfblocks, which is inherently coarse.

### Added

- **In-app volume.** `-`/`+` step the volume by 1 % (the numpad sends the
  same characters; `=` is `+` without Shift), `[`/`]` by 5 %. The quality
  row always shows `♪ NN%`, and for two seconds after a change the progress
  bar gives way to a full-width slider drawn with eighth-block cells, so
  single-percent steps are visible even on a narrow terminal. The value is
  persisted as `Volume` in `config.toml` and re-applied to mpv when the
  daemon starts; it travels over a new lightweight `VolumeChanged` event so a
  held key never spams MPRIS. Note this is mpv's software volume: 100 % is
  unity gain (bit-perfect), anything lower is digital attenuation.
- **Quality + traffic in the now-playing bar for songs.** The quality row now
  leads with the actual codec (`FLAC`, `MP3`, ... from mpv, falling back to
  the file suffix) instead of mpv's decoded sample format, drops the
  misleading `32-bit` when a lossy codec decodes to float, and appends the
  measured bitrate plus the network download speed:
  `FLAC │ 16-bit │ 44.1kHz │ Stereo │ 1014 kbps │ ↓ 350.0 KB/s`. Stats travel
  over a new lightweight `StreamStatsChanged` event so MPRIS is not spammed.
- **Digit page shortcuts.** `1`-`6` switch pages exactly like `F1`-`F6`, for
  terminals and multiplexers that swallow function keys. Text inputs still
  capture digits.

- **Internet radio stations.** The Quick Play page (F3) gains a **Radio**
  option listing the stations configured on the server
  (`getInternetRadioStations`, e.g. Navidrome's *Radios* page). `Enter` plays
  a station as a live stream straight through mpv (bypassing the
  download-then-load pre-buffer, which a live stream would stall). The
  now-playing bar shows `● LIVE <elapsed> │ <kbps> │ <KB/s>` instead of a
  progress bar; pause/resume rejoins the stream live; stations are never
  scrobbled or gapless-prefetched and have no star / add-to-playlist actions
  on any page. A station whose server-supplied stream URL is not plain
  http(s) is refused rather than handed to mpv, and a server with no stations
  configured lists as empty instead of erroring. Closes #34.

- **Nix flake packaging.** `nix build` produces the binary from the flake at
  the repo root. Thanks to @Soliprem (#33).

## [0.6.1] - 2026-06-27

### Fixed

- **MPRIS media controls on GNOME.** The GNOME Shell media-controls widget now
  appears and shows cover art. Two bugs were behind it: `CanPlay` was never
  pushed via `PropertiesChanged`, so spec-compliant caching consumers (GNOME)
  kept it `false` forever and never showed the widget; and the cover art
  pointed at a remote authenticated Subsonic URL the widget won't load. The
  cover is now mirrored to a local `file://`, the same way the desktop
  notifications already do. Thanks to @semsemyonoff.
- **PipeWire stream name.** The audio stream now identifies as "ferrosonic" in
  the mixer (pavucontrol and similar) instead of "mpv".

## [0.6.0] - 2026-06-21

### Added

- **OS keychain credential storage (default).** Entering your password on the
  Server page (F5) now stores it in the operating system's keychain (Secret
  Service / GNOME Keyring / KWallet on Linux, Keychain on macOS) and writes
  only a `PasswordKeyring = true` marker to `config.toml`, never the plaintext;
  an existing inline password migrates on next save. On a machine with no
  usable keychain (headless, no unlocked Secret Service) it falls back to an
  inline write and the Server page says so. The Linux backend is pure-Rust
  (zbus Secret Service), so the static release binary keeps no `libdbus` C
  dependency. Resolution order is now
  env > `PasswordEval` > `PasswordFile` > keychain > inline.

- **`PasswordEval` config option.** Run a command and use its output as the
  password, so no secret need sit in `config.toml`. Accepts a shell string
  (`PasswordEval = "pass show navidrome"`) or an argv array
  (`["sops", "-d", "~/x"]`), resolves at startup in the order
  env > `PasswordEval` > `PasswordFile` > inline. Hardened for the headless
  daemon: stdin closed, own session, 30s timeout with a process-group kill,
  fatal-on-failure (never a stale fallback), output zeroized, and the secret
  never passed via argv or env. Works across distros and macOS via `/bin/sh`.

- **Desktop notifications on track change.** A freedesktop.org notification
  (any Linux daemon: mako, dunst, GNOME, KDE) with cover art, fired from the
  daemon so it shows whether or not the TUI is open. On by default; toggle
  under Settings, Notifications. Cover fetched at 512px for sharp icons.

- **Library selection.** On servers with more than one music folder, press `f`
  on the Library page to cycle the server's libraries and "All" (`getMusicFolders`).
  Defaults to the server's first (default) library rather than all; the choice
  scopes the artist tree, album list, random songs, and search via
  `musicFolderId`, shows in the pane title, and is remembered across restarts.

- **Playlist editing.** Rename, delete, add songs, remove songs, and reorder
  server playlists from the Playlists page (`R` rename, `D` delete with a
  confirm, `d` remove a song, `J`/`K` reorder). Press `a` on any highlighted
  song (Library, Queue, Quick Play, or a playlist) to add it to a playlist via
  a picker. Reordering rewrites the playlist in one request, since the Subsonic
  API has no in-place move.

### Changed

- **`config.toml` is now written owner-only (`0600`).** It may hold an inline
  password in the keychain-fallback case, so the file is no longer
  world-readable on shared machines.
- **Resume re-clocks cleanly.** Pausing releases the audio-device rate pin so
  other apps (a browser) play at their own rate; resuming compares the device
  rate to the track's and, if they differ, switches and waits the settle
  before audio, so resume is gapless. Same rate resumes at once.
- **Auto-continue no longer replays a track** until the library is exhausted.
- **Changed cover art shows fresh.** The in-memory cover cache clears on a
  library refresh (also at startup and `Ctrl+R`) and when a new album plays.

- **No gap at song start when the sample rate changes.** Loading an album
  recorded at a different sample rate than the last one used to start the
  song and then re-clock the audio device a moment later, leaving an audible
  gap in the first instant of music. Now the track loads silently, the device
  re-clocks to the new rate during that silence, and playback begins only once
  the rate is locked. Tracks at the same rate start with no added delay. A new
  advanced setting `RateSwitchDelayMs` (default 500) tunes the silent settle
  for DACs that re-lock slowly.

### Fixed

- **Resume works on mpv older than 0.38 (issue #30).** Resume-from-pause
  reloads the track at the saved offset using mpv's 5-argument `loadfile`
  (`start=`), which only exists in mpv 0.38+; on older mpv the command was
  rejected (`invalid parameter`) and playback skipped to the next track. The
  daemon now detects the mpv version and falls back to a load-then-seek path
  below 0.38, while keeping the precise decode-from-offset form on 0.38+. A
  non-finite saved position can no longer emit a malformed `start=`, and the
  Server page and daemon log advise when mpv is below 0.38.
- **Albums show the current cover, not stale embedded art.** The now-playing
  cover and the desktop notification now use the album cover rather than the
  song's embedded image, which Navidrome keeps serving even after the album
  cover is changed.
- **Gapless no longer desyncs the queue.** A race let two preloads append the
  same next track to mpv, leaving a duplicate that played once extra, so the
  highlight and now-playing ran one song ahead of the audio. Preload is now
  single-flight, guarded under the mpv lock.
- **Streams are no longer transcoded by the server.** The stream request now
  asks for the original file (`format=raw`), so playback is bit-perfect from
  source instead of whatever format the server would transcode to by default.

## [0.5.1] - 2026-06-19

### Added

- **Scrobbling.** Plays are reported to the server so play counts, last-played,
  and Last.fm/ListenBrainz (if you've linked them in Navidrome) all update. On
  servers with the OpenSubsonic `playbackReport` extension (Navidrome 0.62+) it
  reports playback state and the server decides; otherwise it uses classic
  `scrobble`, marking a play once you've heard half the track or four minutes.
  On by default; toggle under Settings -> Scrobble.
- **Save the queue as a playlist.** Press `s` on the Queue page, type a
  name, and Enter creates a server-side playlist from the queue in order.
  Esc cancels.

### Changed

- **Drill into any artist from search.** Enter on a matched artist opens its
  albums; a greyed artist shown because one of its albums *or songs* matched
  is now selectable too, so Enter on it reveals the rest of that artist's
  catalogue. The matched song stays nested under its own album, and the
  album's other tracks load into the right pane when you highlight it. Press
  Enter on an album to play it.
- **Matched text is highlighted** in search results, so you can see at a
  glance why each row came back.
- **Highlighting a search song follows its album.** Moving onto a song in
  the search results loads that song's whole album into the right pane with
  the song itself selected, so pressing Right lands on the matched track
  instead of the first one.
- **Library search is now one unified search.** Typing after `/` searches
  artists, albums, and songs at once; the old `/` `//` `///` scope cycle is
  gone. Results form a tree that stops at the match: an artist match is a
  single row (Enter expands its full catalog), a matched album nests under
  its artist (greyed when only the album matched) and loads its tracks into
  the song pane when you highlight it, and a matched song nests under its
  album and artist (both greyed) so you can see where it lives.

### Fixed

- Searching for an artist now lists and plays their albums; expanding a
  searched artist was previously a no-op.
- Search matches songs by title only. A query like `beach` no longer lists
  every track by an artist whose name contains it; albums likewise show only
  when their own name matches.
- `q` while viewing search results returns to the artist tree instead of
  quitting; an active search box types a literal `q`.

## [0.5.0] - 2026-06-15

### Added

- **Album-list view on the Library page.** Press `v` to flip the left
  pane between the artist tree (default) and a flat list of every album;
  `s` cycles the sort between album name (A-Z) and original release date
  (oldest first). Rows lead with the album name, then year and artist
  (muted). The right pane follows the cursor, and the pane title shows an
  `Artists -> Albums` toggle hint that recolours with the active mode.
- **Albums in the artist tree** are now ordered by original release date.

### Changed

- **Toolbar Stop now clears the queue** (it was keeping it, like Pause).
  MPRIS / media-key Stop still keeps the current track per spec.
- **The queue is cleared when the daemon exits**, so a fresh start no
  longer brings back the album you were last playing.
- **The daemon exits on its own** once nothing is playing and no TUI is
  connected, instead of lingering forever.

### Fixed

- **Quit no longer hangs.** The TUI now exits immediately on quit /
  `super+q` / close instead of getting stuck with the runtime unable to
  shut down.
- **No more black background blocks.** Empty areas (after text, blank
  list rows) now show the terminal background instead of black.
- Name sort ignores leading punctuation, so `"Heroes"` sorts under H.
- Transport buttons line up; the Play glyph matches the others.
- Test runs no longer leak background daemons or their mpv children.

## [0.4.1] - 2026-05-11

Two papercuts from 0.4.0 sanded down.

### Changed

- **Stop keeps your queue.** Hitting Stop (the header button,
  bluetooth headphone Stop key, the media widget in waybar / KDE /
  GNOME / Plasma, or `playerctl stop`) no longer wipes the queue.
  Playback halts, the track sits at 0:00, your queue stays exactly
  as it was. Press Play and the same track resumes from the start.
  To actually empty the queue, use the Queue page's Clear action or
  pick a new album / playlist / search result.

### Fixed

- **Daemon failures now show up instead of hiding.** If ferrosonic
  can't reach `ferrosonicd` on launch, you get a clear error
  pointing at the daemon log file plus what to try next (remove a
  stale socket, run with `--standalone`, set `Daemon=false` in
  your config). Previously the TUI silently started in
  single-process mode, so a daemon crash looked like "music stops
  when I close the terminal again" with no clue why.

## [0.4.0] - 2026-05-11

Album art, library-wide search, repeat modes, and seamless album
switches. The Library page and the Now Playing section both got
meaningful upgrades.

### Added

- **Cover art** in the now-playing section. Splits the row
  horizontally — info on the left, art on the right, progress bar
  across the bottom. Detects kitty / iTerm2 / sixel image protocols
  automatically; falls back to half-blocks for terminals that don't
  do graphics (alacritty, foot without sixel, plain xterm). When the
  `chafa` library is installed it's used for substantially higher
  fidelity half-blocks — sextants, octants, braille, Floyd-Steinberg
  dithering, truecolor. Toggled and sized on F6 (Settings). Section
  height auto-shrinks when there's no art to show.
- **Library-wide search.** `/` opens the search bar; press `/` again
  on an empty query to cycle the scope: artists (`/`), albums (`//`),
  songs (`///`). Anything you type hits Subsonic's `search3`
  endpoint, so you find tracks the artist isn't expanded for. The
  bar lights up in your theme's accent colour while you're searching
  so you can tell at a glance. Stale replies from fast typing are
  dropped.
- **Repeat modes.** `r` cycles Off → One → All. `One` re-preloads
  the current track so gapless still works on the loop; `All` wraps
  the queue position when the last track ends. Persisted in config.
- **Auto-continue.** When the queue empties at the end of the last
  track, ferrosonic fetches a fresh roll of random songs from the
  server and keeps playing. Off by default, toggled on F6.
- **Seamless album switches.** Picking a new album or shuffling the
  library no longer mid-cuts audio. Audio stops immediately
  (cleanly, no click), the new track's bytes pre-buffer to local
  disk, and only then does playback resume — guaranteed to start
  cleanly from frame 0 with no stutter regardless of network
  latency. Rapid switches cancel previous downloads so the audio
  always reflects the most recent choice. Gapless playback between
  songs within a queue is unchanged.
- **Settings page redesign**, grouped into Display / Now Playing /
  Playback / System sections. New knobs:
  - **Cover Art Size** (8-24 rows, step 2) — controls the
    now-playing section height when art is visible.
  - **Repeat** (Off / One / All) — mirrors the `r` global key.
  - **Cover Art** (On / Off) — mirrors enabling cover-art display.
- **Two-line footer** so every keybind fits without scrolling.
  Notifications now appear bottom-right under the sample rate
  instead of hiding the keybinds.

### Changed

- **Shuffle keys.** `r` is now Repeat, so shuffle moved: `t`
  shuffles the current context (artist / album / playlist / queue),
  `Shift+T` shuffles the whole library. (Was `s` / `Shift+R` in
  0.3.0.)
- **Global `t` no longer cycles themes.** The theme picker on F6 is
  the entry point; `t` is shuffle-context now.
- The Library page footer puts `n: Star playing` next to
  `m: Star selected` for easier scanning.
- mpv tuning for cleaner transitions: keeps the audio device open
  across track changes (`--audio-stream-silence=yes`), starts
  playback as soon as the decoder has bytes
  (`--cache-pause-initial=no`), no pause-on-underrun
  (`--cache-pause=no`).
- The audio-quality row (format / bit depth / sample rate /
  channels) now appears within ~250 ms of a track change instead of
  waiting up to half a second.
- README documents `chafa` as an optional runtime dependency for
  high-fidelity cover-art rendering.

### Fixed

- The ▶ play indicator no longer sticks on the previous track
  during gapless track advance.
- Protocol-version skew between an old daemon and a new TUI (or
  vice versa) no longer severs the IPC connection — unknown request
  / response variants are reported as errors and the connection
  stays alive.
- Cover art with WebP-encoded album art (Navidrome's default
  output) now decodes correctly; previously only JPEG/PNG worked.

## [0.3.0] - 2026-05-11

The big one. Ferrosonic is now two binaries instead of one, so music keeps
playing when you close the terminal. Page navigation and a few keybinds
have shuffled around to match.

### Added

- `ferrosonicd`, a per-user daemon that owns mpv, the queue, the library
  cache, and the MPRIS server. The TUI talks to it over a Unix socket
  at `$XDG_RUNTIME_DIR/ferrosonic/ferrosonicd.sock`. Music keeps playing
  when you close the terminal, and the queue (with current track index)
  is restored across daemon restarts.
- The TUI auto-spawns `ferrosonicd` on launch if it isn't already
  running. No manual setup needed. Pass `--standalone` to force the
  single-process mode if you want it.
- Star/unstar songs against the Subsonic server. `n` toggles the
  currently-playing song; `m` toggles the highlighted song. Starred
  tracks show a ★ in every list and populate the Quick Play "Starred"
  view.
- Quick Play page (F3) replaces the old Songs page. Two modes: Starred
  (your favourites) and Random (500-song roll, fresh on each visit).
- Settings page gains a Daemon On/Off toggle. Off forces standalone
  mode on subsequent launches; the toggle survives restarts.
- systemd user unit at `contrib/ferrosonicd.service` for users who want
  the daemon at login.
- MPRIS now pushes `PropertiesChanged` signals instead of waiting to be
  polled, so waybar and similar clients see updates immediately.

### Changed

- F-key page order. F1 is now Library (was Songs), F2 is Queue (was
  Artists), F3 is Quick Play (was Queue). Playlists, Server, Settings
  stay at F4/F5/F6.
- Page renames. Songs to Quick Play, Artists to Library.
- `n` is now "star currently-playing". "Add next" moved to `i` on
  Library and Playlists. `m` is new, "star highlighted song".
- Config gains `Daemon = true/false` (default true), `Cava`, `CavaSize`,
  and an optional `PasswordFile` field that reads the password from a
  separate file.
- Render path holds a read lock on daemon state and a write lock on
  client state. Previously it held a write lock across both halves
  for the duration of each frame, which contended with the playback
  poll, MPRIS, and the event pump. These now run in parallel with
  rendering.
- mpv IPC and PipeWire shell-outs are async. No more blocking syscalls
  on the tokio runtime, so a slow mpv command can't freeze a worker
  thread.
- Cava config file is per-process via `tempfile`. Running two TUIs at
  once no longer fights over a shared config path.
- Wire schema (`DaemonRequest` / `DaemonResponse` / `DaemonEvent`) is
  externally tagged JSON, inspectable with `socat`.

### Fixed

- Removing the currently-playing song from the queue advances to the
  next song, or stops cleanly if it was the last one. Previously mpv
  kept playing a "ghost" track that wasn't in the queue.
- mpv health check verifies the child process hasn't exited. Previously
  it only checked whether we still held the buffered reader handle.
- The three id-keyed library caches (artist albums, album songs,
  playlist songs) are now bounded at 50/100/50. They were growing
  without limit.
- Footer sample rate uses float math. 44.1kHz instead of 44kHz.
- Terminal is restored on panic via `panic::set_hook` and an RAII
  guard. Signal handlers (SIGTERM/SIGINT/SIGHUP) trigger a clean exit
  too. No more raw-mode-stuck shells after a crash.
- MPRIS property updates no longer hold the state lock across the
  D-Bus `await`. This fixes an artist-expand freeze caused by D-Bus
  contention.
- Subsonic password is scrubbed before crossing the daemon socket.
  The TUI doesn't need it; only the daemon makes server requests.
- F1-F6 work even while typing in a Server text field or the Library
  filter input. Leaving the Server page with unsaved edits reverts
  the form.

### Removed

- The "ferrosonic-ng fork" notice in the README. The install script
  and README now point at `jaidaken/ferrosonic`.

---

## [0.2.2] - 2026-01-31

- Fix artist list scrolling to bottom on click. Clicking an artist no
  longer jumps the viewport.

## [0.2.1] - 2026-01-29

- Add OpenSSL dev headers to build dependencies in README.

## [0.2.0] - 2026-01-28

Internal refactor; no behaviour changes.

- Refactor `app/mod.rs` (2495 lines) into 10 focused submodules
  (~300 lines each).
- Split `mouse.rs` into page-specific handler files (`mouse_artists.rs`,
  `mouse_playlists.rs`).
- Extract built-in theme TOML data into `theme_builtins.rs`.
- Remove ~620 lines of dead code (`audio/queue.rs`, unused methods and
  structs).
- Remove blanket `#![allow(dead_code)]` from three modules.
- Fix all 16 clippy warnings.
- Add missing `tempfile` dev-dependency for config tests.

## [0.1.0] - 2026-01-27

Initial public release.
