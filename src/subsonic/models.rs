//! Subsonic API response models.

use serde::{Deserialize, Serialize};

/// Top-level envelope every Subsonic endpoint wraps its payload in.
#[derive(Debug, Deserialize)]
pub struct SubsonicResponse<T> {
    /// The single `subsonic-response` object.
    #[serde(rename = "subsonic-response")]
    pub subsonic_response: SubsonicResponseInner<T>,
}

/// Body of the `subsonic-response` envelope.
#[derive(Debug, Deserialize)]
pub struct SubsonicResponseInner<T> {
    /// `"ok"` or `"failed"`.
    pub status: String,
    /// Subsonic API version the server speaks.
    pub version: String,
    /// Error detail when `status` is `"failed"`.
    #[serde(default)]
    pub error: Option<ApiError>,
    /// Endpoint-specific payload, flattened into the envelope.
    #[serde(flatten)]
    pub data: Option<T>,
}

/// Payload of `getOpenSubsonicExtensions`: the extensions the server supports.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OpenSubsonicExtensionsData {
    /// Supported extensions; empty on a non-OpenSubsonic server.
    #[serde(rename = "openSubsonicExtensions", default)]
    pub extensions: Vec<OpenSubsonicExtension>,
}

/// One advertised `OpenSubsonic` extension.
#[derive(Debug, Clone, Deserialize)]
pub struct OpenSubsonicExtension {
    /// Extension key, e.g. `playbackReport`.
    pub name: String,
    /// Supported versions of the extension.
    #[serde(default)]
    pub versions: Vec<i32>,
}

/// One lyric line. `start` is milliseconds from the track start; unsynced lyrics omit it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricLine {
    /// Start time in milliseconds, before the track offset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<i32>,
    /// Line text; empty for an instrumental gap.
    #[serde(default)]
    pub value: String,
}

/// One lyrics track: an `OpenSubsonic` `structuredLyrics` entry, or a legacy plain-text `getLyrics` body.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    /// Language tag, `und` when unknown.
    #[serde(default)]
    pub lang: String,
    /// Milliseconds to apply to every line start; positive shows lines sooner.
    #[serde(default)]
    pub offset: Option<i32>,
    /// True when every line carries a start time.
    #[serde(default)]
    pub synced: bool,
    /// Lines in start order (synced) or reading order (unsynced).
    #[serde(default)]
    pub line: Vec<LyricLine>,
}

impl Lyrics {
    /// Unsynced lyrics from a plain-text body; `None` when it holds no text.
    #[must_use]
    pub fn from_plain(text: &str) -> Option<Self> {
        let line: Vec<LyricLine> = text
            .lines()
            .map(|l| LyricLine {
                start: None,
                value: l.trim_end().to_string(),
            })
            .collect();
        line.iter().any(|l| !l.value.is_empty()).then(|| Self {
            lang: "und".to_string(),
            offset: None,
            synced: false,
            line,
        })
    }

    /// The best usable track of a server's list: the first synced one with lines, else the first with lines.
    #[must_use]
    pub fn best_of(list: Vec<Self>) -> Option<Self> {
        let mut usable = list.into_iter().filter(|l| !l.line.is_empty());
        let first = usable.next()?;
        if first.synced {
            return Some(first);
        }
        Some(usable.find(|l| l.synced).unwrap_or(first))
    }

    /// Index of the line sung at `position` seconds: the last line whose
    /// offset-adjusted start has passed. `None` for unsynced lyrics or before the first line.
    #[must_use]
    pub fn current_line(&self, position: f64) -> Option<usize> {
        if !self.synced {
            return None;
        }
        let offset = self.offset.unwrap_or(0);
        let now_ms = position * 1000.0;
        self.line.iter().rposition(|l| {
            l.start
                .is_some_and(|s| f64::from(s.saturating_sub(offset)) <= now_ms)
        })
    }
}

/// Payload of `getLyricsBySongId`.
#[derive(Debug, Deserialize)]
pub struct LyricsListData {
    /// The `lyricsList` result object; absent when the song has no lyrics.
    #[serde(rename = "lyricsList", default)]
    pub lyrics_list: LyricsList,
}

/// Lyrics tracks inside `getLyricsBySongId`.
#[derive(Debug, Default, Deserialize)]
pub struct LyricsList {
    /// One entry per lyrics track (language or synced/unsynced variant).
    #[serde(rename = "structuredLyrics", default)]
    pub structured_lyrics: Vec<Lyrics>,
}

/// Payload of the legacy `getLyrics`.
#[derive(Debug, Default, Deserialize)]
pub struct LegacyLyricsData {
    /// The `lyrics` result object; empty when nothing matched.
    #[serde(default)]
    pub lyrics: LegacyLyrics,
}

/// Plain-text lyrics body of the legacy `getLyrics`.
#[derive(Debug, Default, Deserialize)]
pub struct LegacyLyrics {
    /// Lyrics text, newline separated.
    #[serde(default)]
    pub value: String,
}

/// Error object returned when a Subsonic call fails.
#[derive(Debug, Deserialize)]
pub struct ApiError {
    /// Subsonic error code.
    pub code: i32,
    /// Human-readable error message.
    pub message: String,
}

/// Payload of `getStarred2`.
#[derive(Debug, Deserialize)]
pub struct StarredSongsData {
    /// The `starred2` result object.
    #[serde(rename = "starred2")]
    pub starred_songs: StarredSongs,
}

/// Starred items list inside `getStarred2`.
#[derive(Debug, Deserialize)]
pub struct StarredSongs {
    /// Starred songs; empty when none are starred.
    #[serde(default)]
    pub song: Vec<Child>,
}

/// Payload of `getRandomSongs`.
#[derive(Debug, Deserialize)]
pub struct RandomSongsData {
    /// The `randomSongs` result object.
    #[serde(rename = "randomSongs")]
    pub random_songs: RandomSongs,
}

/// Random songs list inside `getRandomSongs`.
#[derive(Debug, Deserialize)]
pub struct RandomSongs {
    /// Returned songs; empty when the library is empty.
    #[serde(default)]
    pub song: Vec<Child>,
}

/// Payload of `getArtists`.
#[derive(Debug, Deserialize)]
pub struct ArtistsData {
    /// The alphabetical artist index.
    pub artists: ArtistsIndex,
}

/// Alphabetical index buckets of `getArtists`.
#[derive(Debug, Deserialize)]
pub struct ArtistsIndex {
    /// One bucket per index letter.
    #[serde(default)]
    pub index: Vec<ArtistIndex>,
}

/// One index-letter bucket of artists.
#[derive(Debug, Deserialize)]
pub struct ArtistIndex {
    /// Index letter, e.g. `"A"`.
    pub name: String,
    /// Artists under this letter.
    #[serde(default)]
    pub artist: Vec<Artist>,
}

/// Artist summary as listed in the index and search results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artist {
    /// Unique Subsonic ID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Number of albums by this artist, when the server reports it.
    #[serde(default, rename = "albumCount")]
    pub album_count: Option<i32>,
    /// Cover art ID usable with `getCoverArt`.
    #[serde(default, rename = "coverArt")]
    pub cover_art: Option<String>,
}

/// Payload of `getArtist`.
#[derive(Debug, Deserialize)]
pub struct ArtistData {
    /// The requested artist with albums inlined.
    pub artist: ArtistDetail,
}

/// Artist detail returned by `getArtist`.
#[derive(Debug, Deserialize)]
pub struct ArtistDetail {
    /// Unique Subsonic ID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Albums by this artist.
    #[serde(default)]
    pub album: Vec<Album>,
}

/// Album summary as listed under an artist and in search results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Album {
    /// Unique Subsonic ID.
    pub id: String,
    /// Album title.
    pub name: String,
    /// Album artist name.
    #[serde(default)]
    pub artist: Option<String>,
    /// ID of the album artist.
    #[serde(default, rename = "artistId")]
    pub artist_id: Option<String>,
    /// Cover art ID usable with `getCoverArt`.
    #[serde(default, rename = "coverArt")]
    pub cover_art: Option<String>,
    /// Number of songs on the album.
    #[serde(default, rename = "songCount")]
    pub song_count: Option<i32>,
    /// Total album duration in seconds.
    #[serde(default)]
    pub duration: Option<i32>,
    /// Release year (tagged; may be a remaster year).
    #[serde(default)]
    pub year: Option<i32>,
    /// `OpenSubsonic` original release date; preferred over `year` for sorting.
    #[serde(default, rename = "originalReleaseDate")]
    pub original_release_date: Option<ItemDate>,
    /// Genre label.
    #[serde(default)]
    pub genre: Option<String>,
}

/// `OpenSubsonic` partial date (any component may be absent).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemDate {
    /// Year component.
    #[serde(default)]
    pub year: Option<i32>,
    /// Month component, 1-12.
    #[serde(default)]
    pub month: Option<i32>,
    /// Day component, 1-31.
    #[serde(default)]
    pub day: Option<i32>,
}

impl Album {
    /// Year to sort by: the original release year when the server provides it,
    /// else the tagged `year`. `None` sorts last.
    ///
    /// ```
    /// use ferrosonic::subsonic::models::{Album, ItemDate};
    /// let mut a = Album { id: "1".into(), name: "x".into(), artist: None,
    ///     artist_id: None, cover_art: None, song_count: None, duration: None,
    ///     year: Some(2015), original_release_date: Some(ItemDate {
    ///         year: Some(1979), month: None, day: None }), genre: None };
    /// assert_eq!(a.sort_year(), Some(1979));
    /// a.original_release_date = None;
    /// assert_eq!(a.sort_year(), Some(2015));
    /// ```
    #[must_use]
    pub fn sort_year(&self) -> Option<i32> {
        self.original_release_date
            .as_ref()
            .and_then(|d| d.year)
            .or(self.year)
    }
}

/// `getAlbumList2` response payload.
#[derive(Debug, Clone, Deserialize)]
pub struct AlbumList2Data {
    /// The album list under `albumList2`.
    #[serde(rename = "albumList2", default)]
    pub album_list2: AlbumList2,
}

/// The `albumList2` object holding the album array.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AlbumList2 {
    /// Albums in the requested sort order and page.
    #[serde(default)]
    pub album: Vec<Album>,
}

/// Payload of `getAlbum`.
#[derive(Debug, Deserialize)]
pub struct AlbumData {
    /// The requested album with songs inlined.
    pub album: AlbumDetail,
}

/// Album detail returned by `getAlbum`.
#[derive(Debug, Deserialize)]
pub struct AlbumDetail {
    /// Unique Subsonic ID.
    pub id: String,
    /// Album title.
    pub name: String,
    /// Album artist name.
    #[serde(default)]
    pub artist: Option<String>,
    /// ID of the album artist.
    #[serde(default, rename = "artistId")]
    pub artist_id: Option<String>,
    /// Release year.
    #[serde(default)]
    pub year: Option<i32>,
    /// Songs on the album, in track order.
    #[serde(default)]
    pub song: Vec<Child>,
}

/// Song / media item. Subsonic calls this `Child`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Child {
    /// Unique Subsonic ID.
    pub id: String,
    /// ID of the containing directory or album.
    #[serde(default)]
    pub parent: Option<String>,
    /// Whether this entry is a directory rather than a song.
    #[serde(default, rename = "isDir")]
    pub is_dir: bool,
    /// Song title.
    pub title: String,
    /// Album title.
    #[serde(default)]
    pub album: Option<String>,
    /// Artist name.
    #[serde(default)]
    pub artist: Option<String>,
    /// ID of the song's artist, when the server provides it.
    #[serde(default, rename = "artistId")]
    pub artist_id: Option<String>,
    /// ID of the song's album, when the server provides it.
    #[serde(default, rename = "albumId")]
    pub album_id: Option<String>,
    /// Track number within the disc.
    #[serde(default)]
    pub track: Option<i32>,
    /// Release year.
    #[serde(default)]
    pub year: Option<i32>,
    /// Genre label.
    #[serde(default)]
    pub genre: Option<String>,
    /// Cover art ID usable with `getCoverArt`.
    #[serde(default, rename = "coverArt")]
    pub cover_art: Option<String>,
    /// File size in bytes.
    #[serde(default)]
    pub size: Option<i64>,
    /// MIME type of the media file.
    #[serde(default, rename = "contentType")]
    pub content_type: Option<String>,
    /// File extension, e.g. `"flac"`.
    #[serde(default)]
    pub suffix: Option<String>,
    /// Duration in seconds.
    #[serde(default)]
    pub duration: Option<i32>,
    /// Bit rate in kbit/s.
    #[serde(default, rename = "bitRate")]
    pub bit_rate: Option<i32>,
    /// Source sample rate in Hz (`OpenSubsonic` extension). With `format=raw`
    /// streams this is the rate mpv decodes, so it predicts a device re-clock
    /// between two tracks before either one loads.
    #[serde(
        default,
        rename = "samplingRate",
        skip_serializing_if = "Option::is_none"
    )]
    pub sampling_rate: Option<i32>,
    /// Server-side file path.
    #[serde(default)]
    pub path: Option<String>,
    /// Disc number for multi-disc albums.
    #[serde(default, rename = "discNumber")]
    pub disc_number: Option<i32>,
    /// Star timestamp; present only when the song is starred.
    #[serde(default)]
    pub starred: Option<String>,
    /// The account's own rating, 1 to 5; absent when unrated.
    #[serde(
        default,
        rename = "userRating",
        deserialize_with = "de_user_rating",
        skip_serializing_if = "Option::is_none"
    )]
    pub user_rating: Option<u8>,
    /// Raw stream URL when this entry is an internet radio station rather
    /// than a library song. Playback hands this to mpv directly instead of
    /// building a `rest/stream` URL from `id`. Never set by the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radio_stream_url: Option<String>,
}

/// Highest Subsonic rating.
pub const MAX_RATING: u8 = 5;

/// A rating outside 1 to 5 (servers send 0 for none) reads as unrated.
fn de_user_rating<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    let raw = Option::<u8>::deserialize(d)?;
    Ok(raw.filter(|r| (1..=MAX_RATING).contains(r)))
}

impl Child {
    /// Rating as the MPRIS `xesam:userRating` value (0.0 to 1.0); `None` when unrated.
    ///
    /// ```
    /// use ferrosonic::subsonic::models::Child;
    /// let c = Child { user_rating: Some(4), ..Default::default() };
    /// assert_eq!(c.mpris_rating(), Some(0.8));
    /// assert_eq!(Child::default().mpris_rating(), None);
    /// ```
    #[must_use]
    pub fn mpris_rating(&self) -> Option<f64> {
        self.user_rating
            .map(|r| f64::from(r) / f64::from(MAX_RATING))
    }

    /// Cover art ID preferring the album cover over the per-song embedded art.
    ///
    /// Navidrome serves the song `coverArt` (`mf-<id>`) as the file's embedded
    /// image, which goes stale when the album cover is changed. The album
    /// `coverArt` (`al-<albumId>`) reflects the current cover, so prefer it
    /// whenever the song points at embedded art and an album ID is known.
    ///
    /// ```
    /// use ferrosonic::subsonic::models::Child;
    /// let mut c = Child { id: "1".into(), title: "x".into(),
    ///     cover_art: Some("mf-9_abc".into()), album_id: Some("al7".into()),
    ///     ..Default::default() };
    /// assert_eq!(c.cover_id().as_deref(), Some("al-al7"));
    /// c.cover_art = Some("al-al7".into());
    /// assert_eq!(c.cover_id().as_deref(), Some("al-al7"));
    /// ```
    #[must_use]
    pub fn cover_id(&self) -> Option<String> {
        match (&self.cover_art, &self.album_id) {
            (Some(ca), Some(aid)) if ca.starts_with("mf-") => Some(format!("al-{aid}")),
            _ => self.cover_art.clone(),
        }
    }

    /// ID prefix that namespaces radio stations away from song IDs.
    pub const RADIO_ID_PREFIX: &'static str = "radio:";

    /// Whether this entry is an internet radio station (see `radio_stream_url`).
    ///
    /// ```
    /// use ferrosonic::subsonic::models::Child;
    /// let song = Child { id: "1".into(), ..Default::default() };
    /// assert!(!song.is_radio());
    /// let radio = Child { radio_stream_url: Some("http://x/y".into()), ..Default::default() };
    /// assert!(radio.is_radio());
    /// ```
    #[must_use]
    pub const fn is_radio(&self) -> bool {
        self.radio_stream_url.is_some()
    }

    /// Whether moving from this track to `next` re-clocks the audio device:
    /// both source rates are known and they differ. An unknown or
    /// non-positive rate on either side reads as "no switch known".
    ///
    /// ```
    /// use ferrosonic::subsonic::models::Child;
    /// let at = |r| Child { sampling_rate: r, ..Default::default() };
    /// assert!(at(Some(44_100)).needs_rate_switch_to(&at(Some(96_000))));
    /// assert!(!at(Some(96_000)).needs_rate_switch_to(&at(Some(96_000))));
    /// assert!(!at(Some(44_100)).needs_rate_switch_to(&at(None)));
    /// assert!(!at(None).needs_rate_switch_to(&at(Some(96_000))));
    /// assert!(!at(Some(0)).needs_rate_switch_to(&at(Some(96_000))));
    /// ```
    #[must_use]
    pub fn needs_rate_switch_to(&self, next: &Self) -> bool {
        let known = |r: Option<i32>| r.filter(|&hz| hz > 0);
        match (known(self.sampling_rate), known(next.sampling_rate)) {
            (Some(from_hz), Some(to_hz)) => from_hz != to_hz,
            _ => false,
        }
    }

    /// Whether a server-supplied station URL is safe to hand to the player.
    ///
    /// The stream URL is the only playable URL the client does not build itself,
    /// so a hostile or compromised server controls it completely. Restricting it
    /// to `http`/`https` stops `file://` reads and other local schemes mpv accepts.
    ///
    /// ```
    /// use ferrosonic::subsonic::models::Child;
    /// assert!(Child::is_playable_stream_url("http://stream.example/live"));
    /// assert!(Child::is_playable_stream_url("https://stream.example/live"));
    /// assert!(!Child::is_playable_stream_url("file:///etc/passwd"));
    /// assert!(!Child::is_playable_stream_url("not a url"));
    /// ```
    #[must_use]
    pub fn is_playable_stream_url(raw: &str) -> bool {
        url::Url::parse(raw).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
    }

    /// Build a queue entry for an internet radio station, or `None` when the
    /// server's stream URL is not a plain http(s) URL. The ID is namespaced
    /// with [`Self::RADIO_ID_PREFIX`] so it can never collide with a song ID
    /// (star index, playing indicator, scrobble state).
    #[must_use]
    pub fn from_radio_station(station: &InternetRadioStation) -> Option<Self> {
        if !Self::is_playable_stream_url(&station.stream_url) {
            return None;
        }
        Some(Self {
            id: format!("{}{}", Self::RADIO_ID_PREFIX, station.id),
            title: station.name.clone(),
            artist: Some("Internet Radio".to_string()),
            radio_stream_url: Some(station.stream_url.clone()),
            ..Default::default()
        })
    }

    /// Duration as `MM:SS`, or `--:--` when unknown.
    #[must_use]
    // Named mins/secs in the Some arm read clearer than an inline map_or_else closure.
    #[allow(clippy::option_if_let_else)]
    pub fn format_duration(&self) -> String {
        match self.duration {
            Some(d) => {
                let mins = d / 60;
                let secs = d % 60;
                format!("{mins:02}:{secs:02}")
            }
            None => "--:--".to_string(),
        }
    }
}

/// Payload of `getMusicFolders`.
#[derive(Debug, Deserialize)]
pub struct MusicFoldersData {
    /// The music-folders wrapper object.
    #[serde(rename = "musicFolders")]
    pub music_folders: MusicFoldersInner,
}

/// Music-folder list inside `getMusicFolders`.
#[derive(Debug, Deserialize)]
pub struct MusicFoldersInner {
    /// Configured libraries; empty on a server with none.
    #[serde(default, rename = "musicFolder")]
    pub music_folder: Vec<MusicFolder>,
}

/// One Subsonic music folder (a server library).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicFolder {
    /// Numeric library ID used as `musicFolderId` in library calls.
    pub id: i64,
    /// Display name of the library.
    pub name: String,
}

/// Payload of `getScanStatus`.
#[derive(Debug, Deserialize)]
pub struct ScanStatusData {
    /// The scan-status object.
    #[serde(rename = "scanStatus")]
    pub scan_status: ScanStatus,
}

/// Media-library scan state; `lastScan` and `folderCount` are Navidrome extensions.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ScanStatus {
    /// True while the server scans its library.
    pub scanning: bool,
    /// Files scanned; the library song count once a scan ends.
    #[serde(default)]
    pub count: Option<i64>,
    /// Folders scanned (Navidrome).
    #[serde(default, rename = "folderCount")]
    pub folder_count: Option<i64>,
    /// Finish time of the last scan (Navidrome), as the server formats it.
    #[serde(default, rename = "lastScan")]
    pub last_scan: Option<String>,
}

/// Payload of `getInternetRadioStations`.
#[derive(Debug, Deserialize)]
pub struct InternetRadioStationsData {
    /// The stations wrapper object; absent entirely on a server with none configured.
    #[serde(default, rename = "internetRadioStations")]
    pub internet_radio_stations: InternetRadioStationsInner,
}

/// Station list inside `getInternetRadioStations`.
#[derive(Debug, Default, Deserialize)]
pub struct InternetRadioStationsInner {
    /// Configured stations; empty when the server has none.
    #[serde(default, rename = "internetRadioStation")]
    pub internet_radio_station: Vec<InternetRadioStation>,
}

/// One internet radio station as configured on the server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InternetRadioStation {
    /// Unique Subsonic ID.
    pub id: String,
    /// Station display name.
    pub name: String,
    /// Direct URL of the audio stream.
    #[serde(rename = "streamUrl")]
    pub stream_url: String,
    /// Station home page, when configured.
    #[serde(default, rename = "homePageUrl")]
    pub home_page_url: Option<String>,
}

/// Payload of `getPlaylists`.
#[derive(Debug, Deserialize)]
pub struct PlaylistsData {
    /// The playlists wrapper object.
    pub playlists: PlaylistsInner,
}

/// Playlist list inside `getPlaylists`.
#[derive(Debug, Deserialize)]
pub struct PlaylistsInner {
    /// All playlists visible to the account.
    #[serde(default)]
    pub playlist: Vec<Playlist>,
}

/// Playlist summary as listed by `getPlaylists`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    /// Unique Subsonic ID.
    pub id: String,
    /// Playlist name.
    pub name: String,
    /// Username of the playlist owner.
    #[serde(default)]
    pub owner: Option<String>,
    /// Number of songs in the playlist.
    #[serde(default, rename = "songCount")]
    pub song_count: Option<i32>,
    /// Total playlist duration in seconds.
    #[serde(default)]
    pub duration: Option<i32>,
    /// Cover art ID usable with `getCoverArt`.
    #[serde(default, rename = "coverArt")]
    pub cover_art: Option<String>,
    /// Whether the playlist is shared publicly.
    #[serde(default)]
    pub public: Option<bool>,
    /// Free-form playlist comment.
    #[serde(default)]
    pub comment: Option<String>,
}

/// Payload of `getPlaylist`.
#[derive(Debug, Deserialize)]
pub struct PlaylistData {
    /// The requested playlist with songs inlined.
    pub playlist: PlaylistDetail,
}

/// Playlist detail returned by `getPlaylist`.
#[derive(Debug, Deserialize)]
pub struct PlaylistDetail {
    /// Unique Subsonic ID.
    pub id: String,
    /// Playlist name.
    pub name: String,
    /// Username of the playlist owner.
    #[serde(default)]
    pub owner: Option<String>,
    /// Number of songs in the playlist.
    #[serde(default, rename = "songCount")]
    pub song_count: Option<i32>,
    /// Total playlist duration in seconds.
    #[serde(default)]
    pub duration: Option<i32>,
    /// Songs in playlist order.
    #[serde(default)]
    pub entry: Vec<Child>,
}

/// Empty payload of `ping`.
#[derive(Debug, Deserialize)]
pub struct PingData {}

/// Payload of `search3`.
#[derive(Debug, Deserialize)]
pub struct Search3Data {
    /// The `searchResult3` object; defaults to empty on no matches.
    #[serde(rename = "searchResult3", default)]
    pub result: SearchResult3,
}

/// Combined artist / album / song search results.
#[derive(Debug, Default, Clone, Deserialize, Serialize)]
pub struct SearchResult3 {
    /// Matching artists.
    #[serde(default)]
    pub artist: Vec<Artist>,
    /// Matching albums.
    #[serde(default)]
    pub album: Vec<Album>,
    /// Matching songs.
    #[serde(default)]
    pub song: Vec<Child>,
}
