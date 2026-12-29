//! Subsonic API client

use std::fmt::Write as _;
use std::sync::Arc;

use reqwest::Client;
use tracing::{debug, info};
use url::Url;

use super::auth::generate_auth_params;
use super::models::{
    Album, AlbumData, AlbumList2Data, Artist, ArtistData, ArtistsData, Child, InternetRadioStation,
    InternetRadioStationsData, LegacyLyricsData, Lyrics, LyricsListData, MusicFolder,
    MusicFoldersData, OpenSubsonicExtensionsData, PingData, Playlist, PlaylistData, PlaylistsData,
    RandomSongsData, ScanStatus, ScanStatusData, Search3Data, SearchResult3, StarredSongsData,
    SubsonicResponse,
};
use crate::error::SubsonicError;
use crate::secret::Secret;

const CLIENT_NAME: &str = "ferrosonic-rs";
const API_VERSION: &str = "1.16.1";

/// HTTP client bound to one configured Subsonic server.
#[derive(Clone)]
pub struct SubsonicClient {
    base_url: Url,
    username: String,
    /// Arc shares the secret across clones without duplicating the heap bytes.
    password: Arc<Secret>,
    http: Client,
    /// Library to scope browse calls to; `None` means all libraries.
    music_folder_id: Option<i64>,
    /// Whether the server advertises `songLyrics`; probed once, shared by clones.
    lyrics_supported: Arc<tokio::sync::OnceCell<bool>>,
}

impl SubsonicClient {
    /// Build a client for `base_url` with token-auth credentials.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub fn new(base_url: &str, username: &str, password: &Secret) -> Result<Self, SubsonicError> {
        Self::with_http(Self::http_client()?, base_url, username, password)
    }

    /// The HTTP client all requests go through. Clones share its open connections.
    pub(crate) fn http_client() -> Result<Client, reqwest::Error> {
        Client::builder()
            .user_agent(CLIENT_NAME)
            // Bound every API call so a hung (not refused) server cannot
            // stall library, star, or scrobble requests indefinitely.
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .build()
    }

    /// Like `new`, over an HTTP client that already exists.
    pub(crate) fn with_http(
        http: Client,
        base_url: &str,
        username: &str,
        password: &Secret,
    ) -> Result<Self, SubsonicError> {
        let base_url = Url::parse(base_url)?;
        Ok(Self {
            base_url,
            username: username.to_string(),
            password: Arc::new(password.clone()),
            http,
            music_folder_id: None,
            lyrics_supported: Arc::new(tokio::sync::OnceCell::new()),
        })
    }

    /// Scope subsequent browse calls to one library, or all when `None`.
    pub const fn set_music_folder(&mut self, id: Option<i64>) {
        self.music_folder_id = id;
    }

    /// Append `musicFolderId` to `endpoint` when a library is selected,
    /// choosing `?` or `&` by whether the endpoint already has a query.
    fn with_folder(&self, endpoint: String) -> String {
        match self.music_folder_id {
            Some(id) => {
                let sep = if endpoint.contains('?') { '&' } else { '?' };
                format!("{endpoint}{sep}musicFolderId={id}")
            }
            None => endpoint,
        }
    }

    #[doc(hidden)]
    #[must_use]
    pub fn base_url(&self) -> &str {
        self.base_url.as_str()
    }

    fn build_url(&self, endpoint: &str) -> Result<Url, SubsonicError> {
        let mut url = self.base_url.join(&format!("rest/{endpoint}"))?;

        let (salt, token) = generate_auth_params(&self.password);

        url.query_pairs_mut()
            .append_pair("u", &self.username)
            .append_pair("t", &token)
            .append_pair("s", &salt)
            .append_pair("v", API_VERSION)
            .append_pair("c", CLIENT_NAME)
            .append_pair("f", "json");

        Ok(url)
    }

    async fn request_action(&self, endpoint: &str) -> Result<(), SubsonicError> {
        let url = self.build_url(endpoint)?;
        let response = self.http.get(url).send().await?;
        let text = response.text().await?;
        let parsed: SubsonicResponse<serde_json::Value> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse response: {e}")))?;
        let inner = parsed.subsonic_response;
        if inner.status != "ok" {
            let (code, message) = match inner.error {
                Some(e) => (e.code, e.message),
                None => (0, "Unknown error".to_string()),
            };
            return Err(SubsonicError::Api { code, message });
        }
        Ok(())
    }

    /// Server-side search across artists, albums, and songs.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn search3(
        &self,
        query: &str,
        artist_count: u32,
        album_count: u32,
        song_count: u32,
    ) -> Result<SearchResult3, SubsonicError> {
        let endpoint = format!(
            "search3?query={}&artistCount={}&albumCount={}&songCount={}",
            urlencoding::encode(query),
            artist_count,
            album_count,
            song_count,
        );
        let data: Search3Data = self.request(&self.with_folder(endpoint)).await?;
        Ok(data.result)
    }

    /// Lyrics for a song: `getLyricsBySongId` when the server advertises `songLyrics`, else the legacy `getLyrics` by artist and title. `None` when the server has none.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_lyrics(
        &self,
        id: &str,
        artist: &str,
        title: &str,
    ) -> Result<Option<Lyrics>, SubsonicError> {
        // An error leaves the cell empty, so the next call asks again.
        let structured = *self
            .lyrics_supported
            .get_or_try_init(|| self.has_extension("songLyrics"))
            .await?;
        if structured {
            let data: LyricsListData = self
                .request(&format!("getLyricsBySongId?id={}", urlencoding::encode(id)))
                .await?;
            return Ok(Lyrics::best_of(data.lyrics_list.structured_lyrics));
        }
        if artist.is_empty() && title.is_empty() {
            return Ok(None);
        }
        let data: LegacyLyricsData = self
            .request(&format!(
                "getLyrics?artist={}&title={}",
                urlencoding::encode(artist),
                urlencoding::encode(title)
            ))
            .await?;
        Ok(Lyrics::from_plain(&data.lyrics.value))
    }

    /// Star the song with `id`.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn star_song(&self, id: &str) -> Result<(), SubsonicError> {
        self.request_action(&format!("star?id={}", urlencoding::encode(id)))
            .await
    }

    /// Remove the star from the song with `id`.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn unstar_song(&self, id: &str) -> Result<(), SubsonicError> {
        self.request_action(&format!("unstar?id={}", urlencoding::encode(id)))
            .await
    }

    /// Set the song's rating to `rating` (1 to 5); 0 clears it.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn set_rating(&self, id: &str, rating: u8) -> Result<(), SubsonicError> {
        self.request_action(&format!(
            "setRating?id={}&rating={rating}",
            urlencoding::encode(id)
        ))
        .await
    }

    /// Create a new server-side playlist `name` containing `song_ids`, in order.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn create_playlist(
        &self,
        name: &str,
        song_ids: &[String],
    ) -> Result<(), SubsonicError> {
        let mut endpoint = format!("createPlaylist?name={}", urlencoding::encode(name));
        for id in song_ids {
            let _ = write!(endpoint, "&songId={}", urlencoding::encode(id));
        }
        self.request_action(&endpoint).await
    }

    /// Rename the playlist `id` to `name`.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn rename_playlist(&self, id: &str, name: &str) -> Result<(), SubsonicError> {
        let endpoint = format!(
            "updatePlaylist?playlistId={}&name={}",
            urlencoding::encode(id),
            urlencoding::encode(name)
        );
        self.request_action(&endpoint).await
    }

    /// Delete the playlist `id`.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn delete_playlist(&self, id: &str) -> Result<(), SubsonicError> {
        let endpoint = format!("deletePlaylist?id={}", urlencoding::encode(id));
        self.request_action(&endpoint).await
    }

    /// Append `song_id` to the end of playlist `id`.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn playlist_add_song(&self, id: &str, song_id: &str) -> Result<(), SubsonicError> {
        let endpoint = format!(
            "updatePlaylist?playlistId={}&songIdToAdd={}",
            urlencoding::encode(id),
            urlencoding::encode(song_id)
        );
        self.request_action(&endpoint).await
    }

    /// Remove the song at zero-based `index` from playlist `id`.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn playlist_remove_index(&self, id: &str, index: usize) -> Result<(), SubsonicError> {
        let endpoint = format!(
            "updatePlaylist?playlistId={}&songIndexToRemove={index}",
            urlencoding::encode(id)
        );
        self.request_action(&endpoint).await
    }

    /// Replace the entire song list of playlist `id` with `song_ids`, in order.
    /// `createPlaylist` with a `playlistId` overwrites the contents (verified
    /// against Navidrome), so this is the primitive for reordering.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn set_playlist_songs(
        &self,
        id: &str,
        song_ids: &[String],
    ) -> Result<(), SubsonicError> {
        let mut endpoint = format!("createPlaylist?playlistId={}", urlencoding::encode(id));
        for sid in song_ids {
            let _ = write!(endpoint, "&songId={}", urlencoding::encode(sid));
        }
        self.request_action(&endpoint).await
    }

    /// List the `OpenSubsonic` extensions the server advertises, by name.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_open_subsonic_extensions(&self) -> Result<Vec<String>, SubsonicError> {
        let data: OpenSubsonicExtensionsData = self.request("getOpenSubsonicExtensions").await?;
        Ok(data.extensions.into_iter().map(|e| e.name).collect())
    }

    /// Whether the server advertises the `OpenSubsonic` extension `name`. A server that
    /// lacks the call (HTTP 404, or a Subsonic error 0, 30 or 70) is a plain Subsonic
    /// server and has none.
    ///
    /// # Errors
    /// Any other failure (login, rate limit, proxy or captive-portal page, transport):
    /// the answer is unknown.
    pub async fn has_extension(&self, name: &str) -> Result<bool, SubsonicError> {
        match self.get_open_subsonic_extensions().await {
            Ok(names) => Ok(names.iter().any(|n| n == name)),
            Err(SubsonicError::Api {
                code: 0 | 30 | 70, ..
            }) => Ok(false),
            Err(SubsonicError::Http(e)) if e.status() == Some(reqwest::StatusCode::NOT_FOUND) => {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// Classic Subsonic scrobble. `submission=false` is now-playing only;
    /// `submission=true` records a played track. `time_ms` backdates the play.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn scrobble(
        &self,
        id: &str,
        submission: bool,
        time_ms: Option<u64>,
    ) -> Result<(), SubsonicError> {
        let mut endpoint = format!(
            "scrobble?id={}&submission={submission}",
            urlencoding::encode(id),
        );
        if let Some(t) = time_ms {
            let _ = write!(endpoint, "&time={t}");
        }
        self.request_action(&endpoint).await
    }

    /// `OpenSubsonic` `reportPlayback` (extension `playbackReport`). Reports a
    /// playback-timeline state; the server owns the scrobble decision.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn report_playback(
        &self,
        media_id: &str,
        position_ms: u64,
        state: &str,
        ignore_scrobble: bool,
    ) -> Result<(), SubsonicError> {
        let endpoint = format!(
            "reportPlayback?mediaId={}&mediaType=song&positionMs={position_ms}&state={state}&ignoreScrobble={ignore_scrobble}",
            urlencoding::encode(media_id),
        );
        self.request_action(&endpoint).await
    }

    async fn request<T>(&self, endpoint: &str) -> Result<T, SubsonicError>
    where
        T: serde::de::DeserializeOwned,
    {
        let url = self.build_url(endpoint)?;
        debug!(
            "Requesting: {}",
            url.as_str().split('?').next().unwrap_or("")
        );

        let response = self.http.get(url).send().await?;
        // Subsonic answers errors with 200 and a JSON body; any other status (a proxy or
        // login page, rate limit, missing route) is a transport fault, not Parse.
        response.error_for_status_ref()?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<T> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse response: {e}")))?;

        let inner = parsed.subsonic_response;

        if inner.status != "ok" {
            if let Some(error) = inner.error {
                return Err(SubsonicError::Api {
                    code: error.code,
                    message: error.message,
                });
            }
            return Err(SubsonicError::Api {
                code: 0,
                message: "Unknown error".to_string(),
            });
        }

        inner
            .data
            .ok_or_else(|| SubsonicError::Parse("Empty response data".to_string()))
    }

    /// Probe connectivity and credentials via the `ping` endpoint.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn ping(&self) -> Result<(), SubsonicError> {
        let url = self.build_url("ping")?;
        debug!("Pinging server");

        let response = self.http.get(url).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<PingData> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse ping response: {e}")))?;

        if parsed.subsonic_response.status != "ok" {
            let (code, message) = match parsed.subsonic_response.error {
                Some(e) => (e.code, e.message),
                None => (0, "Unknown error".to_string()),
            };
            return Err(SubsonicError::Api { code, message });
        }

        info!("Server ping successful");
        Ok(())
    }

    /// Fetch the account's starred songs.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_starred_songs(&self) -> Result<Vec<Child>, SubsonicError> {
        let data: StarredSongsData = self.request("getStarred2").await?;
        let songs = data.starred_songs.song;

        debug!("Fetched {} songs", songs.len());
        Ok(songs)
    }

    /// List the server's configured music folders (libraries).
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_music_folders(&self) -> Result<Vec<MusicFolder>, SubsonicError> {
        let data: MusicFoldersData = self.request("getMusicFolders").await?;
        Ok(data.music_folders.music_folder)
    }

    /// Report whether the server scans its library, and what its last scan found.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_scan_status(&self) -> Result<ScanStatus, SubsonicError> {
        let data: ScanStatusData = self.request("getScanStatus").await?;
        Ok(data.scan_status)
    }

    /// Fetch a batch of 500 random songs.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_random_songs(&self) -> Result<Vec<Child>, SubsonicError> {
        let data: RandomSongsData = self
            .request(&self.with_folder("getRandomSongs?size=500".into()))
            .await?;
        let songs = data.random_songs.song;

        debug!("Fetched {} songs", songs.len());
        Ok(songs)
    }

    /// Fetch the full artist index, flattened across index letters.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_artists(&self) -> Result<Vec<Artist>, SubsonicError> {
        let data: ArtistsData = match self.request(&self.with_folder("getArtists".into())).await {
            Ok(d) => d,
            // Navidrome answers an empty (or scoped-empty) library with error 70
            // instead of an empty index; treat it as no artists, not a failure.
            Err(SubsonicError::Api { code: 70, .. }) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };

        let artists: Vec<Artist> = data
            .artists
            .index
            .into_iter()
            .flat_map(|idx| idx.artist)
            .collect();

        debug!("Fetched {} artists", artists.len());
        Ok(artists)
    }

    /// Fetch one page of the album list with the given Subsonic `type` sort.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails or the server reports an API error.
    pub async fn get_album_list2(
        &self,
        sort_type: &str,
        size: u32,
        offset: u32,
    ) -> Result<Vec<Album>, SubsonicError> {
        let data: AlbumList2Data = self
            .request(&self.with_folder(format!(
                "getAlbumList2?type={sort_type}&size={size}&offset={offset}"
            )))
            .await?;
        Ok(data.album_list2.album)
    }

    /// Fetch the entire album library by paging `getAlbumList2` until a short page.
    ///
    /// # Errors
    ///
    /// Returns an error if any page request fails.
    pub async fn get_all_albums(&self) -> Result<Vec<Album>, SubsonicError> {
        const PAGE: u32 = 500;
        let mut all: Vec<Album> = Vec::new();
        let mut offset = 0;
        loop {
            let page = self
                .get_album_list2("alphabeticalByName", PAGE, offset)
                .await?;
            let got = page.len();
            all.extend(page);
            if got < PAGE as usize {
                break;
            }
            offset += PAGE;
        }
        debug!("Fetched {} albums", all.len());
        Ok(all)
    }

    /// Fetch one artist and their albums.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_artist(&self, id: &str) -> Result<(Artist, Vec<Album>), SubsonicError> {
        let url = self.build_url(&format!("getArtist?id={id}"))?;
        debug!("Fetching artist: {}", id);

        let response = self.http.get(url).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<ArtistData> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse artist response: {e}")))?;

        if parsed.subsonic_response.status != "ok" {
            let (code, message) = match parsed.subsonic_response.error {
                Some(e) => (e.code, e.message),
                None => (0, "Unknown error".to_string()),
            };
            return Err(SubsonicError::Api { code, message });
        }

        let detail = parsed
            .subsonic_response
            .data
            .ok_or_else(|| SubsonicError::Parse("Empty artist data".to_string()))?
            .artist;

        let artist = Artist {
            id: detail.id,
            name: detail.name.clone(),
            album_count: Some(crate::num::i32_sat(detail.album.len())),
            cover_art: None,
        };

        debug!(
            "Fetched artist {} with {} albums",
            detail.name,
            detail.album.len()
        );
        Ok((artist, detail.album))
    }

    /// Fetch one album and its songs.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_album(&self, id: &str) -> Result<(Album, Vec<Child>), SubsonicError> {
        let url = self.build_url(&format!("getAlbum?id={id}"))?;
        debug!("Fetching album: {}", id);

        let response = self.http.get(url).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<AlbumData> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse album response: {e}")))?;

        if parsed.subsonic_response.status != "ok" {
            let (code, message) = match parsed.subsonic_response.error {
                Some(e) => (e.code, e.message),
                None => (0, "Unknown error".to_string()),
            };
            return Err(SubsonicError::Api { code, message });
        }

        let detail = parsed
            .subsonic_response
            .data
            .ok_or_else(|| SubsonicError::Parse("Empty album data".to_string()))?
            .album;

        let album = Album {
            id: detail.id,
            name: detail.name.clone(),
            artist: detail.artist,
            artist_id: detail.artist_id,
            cover_art: None,
            song_count: Some(crate::num::i32_sat(detail.song.len())),
            duration: None,
            year: detail.year,
            original_release_date: None,
            genre: None,
        };

        debug!(
            "Fetched album {} with {} songs",
            detail.name,
            detail.song.len()
        );
        Ok((album, detail.song))
    }

    /// Fetch the internet radio stations configured on the server.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_internet_radio_stations(
        &self,
    ) -> Result<Vec<InternetRadioStation>, SubsonicError> {
        let data: InternetRadioStationsData = self.request("getInternetRadioStations").await?;
        let stations = data.internet_radio_stations.internet_radio_station;
        debug!("Fetched {} radio stations", stations.len());
        Ok(stations)
    }

    /// Fetch all playlists visible to the account.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_playlists(&self) -> Result<Vec<Playlist>, SubsonicError> {
        let data: PlaylistsData = self.request("getPlaylists").await?;
        let playlists = data.playlists.playlist;
        debug!("Fetched {} playlists", playlists.len());
        Ok(playlists)
    }

    /// Fetch one playlist and its songs.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_playlist(&self, id: &str) -> Result<(Playlist, Vec<Child>), SubsonicError> {
        let url = self.build_url(&format!("getPlaylist?id={id}"))?;
        debug!("Fetching playlist: {}", id);

        let response = self.http.get(url).send().await?;
        let text = response.text().await?;

        let parsed: SubsonicResponse<PlaylistData> = serde_json::from_str(&text)
            .map_err(|e| SubsonicError::Parse(format!("Failed to parse playlist response: {e}")))?;

        if parsed.subsonic_response.status != "ok" {
            let (code, message) = match parsed.subsonic_response.error {
                Some(e) => (e.code, e.message),
                None => (0, "Unknown error".to_string()),
            };
            return Err(SubsonicError::Api { code, message });
        }

        let detail = parsed
            .subsonic_response
            .data
            .ok_or_else(|| SubsonicError::Parse("Empty playlist data".to_string()))?
            .playlist;

        let playlist = Playlist {
            id: detail.id,
            name: detail.name.clone(),
            owner: detail.owner,
            song_count: detail.song_count,
            duration: detail.duration,
            cover_art: None,
            public: None,
            comment: None,
        };

        debug!(
            "Fetched playlist {} with {} songs",
            detail.name,
            detail.entry.len()
        );
        Ok((playlist, detail.entry))
    }

    /// `size` is the longest-edge in pixels.
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub async fn get_cover_art(&self, id: &str, size: u32) -> Result<Vec<u8>, SubsonicError> {
        let mut url = self.base_url.join("rest/getCoverArt")?;
        let (salt, token) = generate_auth_params(&self.password);
        url.query_pairs_mut()
            .append_pair("id", id)
            .append_pair("size", &size.to_string())
            .append_pair("u", &self.username)
            .append_pair("t", &token)
            .append_pair("s", &salt)
            .append_pair("v", API_VERSION)
            .append_pair("c", CLIENT_NAME);

        let resp = self.http.get(url).send().await?;
        if !resp.status().is_success() {
            return Err(SubsonicError::Api {
                code: i32::from(resp.status().as_u16()),
                message: format!("getCoverArt HTTP {}", resp.status()),
            });
        }
        let bytes = resp.bytes().await?;
        Ok(bytes.to_vec())
    }

    /// URL mpv should load for a queue entry: the raw station stream for an
    /// internet radio entry, else the signed `rest/stream` URL for the song.
    ///
    /// ```
    /// use ferrosonic::secret::Secret;
    /// use ferrosonic::subsonic::client::SubsonicClient;
    /// use ferrosonic::subsonic::models::Child;
    /// let pw = Secret::from_string("pw".to_string());
    /// let c = SubsonicClient::new("https://example.com/", "alice", &pw).unwrap();
    /// let radio = Child { id: "radio:1".into(), radio_stream_url: Some("http://r/x".into()), ..Default::default() };
    /// assert_eq!(c.stream_url_for(&radio).unwrap(), "http://r/x");
    /// let song = Child { id: "s1".into(), ..Default::default() };
    /// assert!(c.stream_url_for(&song).unwrap().starts_with("https://example.com/rest/stream?"));
    /// ```
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the stream URL cannot be assembled.
    pub fn stream_url_for(&self, entry: &Child) -> Result<String, SubsonicError> {
        entry
            .radio_stream_url
            .as_ref()
            .map_or_else(|| self.get_stream_url(&entry.id), |url| Ok(url.clone()))
    }

    /// Build the signed `rest/stream` URL for `song_id`. Adds Subsonic auth params (`u`, `t`, `s`, `v`, `c`) plus the song `id`. No network IO; this is pure URL assembly.
    ///
    /// ```
    /// use ferrosonic::secret::Secret;
    /// use ferrosonic::subsonic::client::SubsonicClient;
    /// let pw = Secret::from_string("pw".to_string());
    /// let c = SubsonicClient::new("https://example.com/", "alice", &pw).unwrap();
    /// let url = c.get_stream_url("song-42").unwrap();
    /// assert!(url.starts_with("https://example.com/rest/stream?"));
    /// assert!(url.contains("id=song-42"));
    /// assert!(url.contains("u=alice"));
    /// assert!(url.contains("&t="));
    /// assert!(url.contains("&s="));
    /// assert!(url.contains("format=raw"));
    /// ```
    ///
    /// # Errors
    /// Returns a `SubsonicError` if the request fails or the response cannot be parsed.
    pub fn get_stream_url(&self, song_id: &str) -> Result<String, SubsonicError> {
        let mut url = self.base_url.join("rest/stream")?;

        let (salt, token) = generate_auth_params(&self.password);

        url.query_pairs_mut()
            .append_pair("id", song_id)
            .append_pair("u", &self.username)
            .append_pair("t", &token)
            .append_pair("s", &salt)
            .append_pair("v", API_VERSION)
            .append_pair("c", CLIENT_NAME)
            // No server-side transcode: stream the original bytes so the
            // decoded rate matches the source and playback stays bit-perfect.
            .append_pair("format", "raw");

        Ok(url.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl SubsonicClient {
        /// Parse song ID from a stream URL
        fn parse_song_id_from_url(url: &str) -> Option<String> {
            let parsed = Url::parse(url).ok()?;
            parsed
                .query_pairs()
                .find(|(k, _)| k == "id")
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn test_parse_song_id() {
        let url = "https://example.com/rest/stream?id=12345&u=user&t=token&s=salt&v=1.16.1&c=test";
        let id = SubsonicClient::parse_song_id_from_url(url);
        assert_eq!(id, Some("12345".to_string()));
    }

    #[test]
    fn test_parse_song_id_missing() {
        let url = "https://example.com/rest/stream?u=user";
        let id = SubsonicClient::parse_song_id_from_url(url);
        assert_eq!(id, None);
    }
}
