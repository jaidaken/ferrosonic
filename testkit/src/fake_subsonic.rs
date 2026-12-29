//! Wiremock wrapper for the Subsonic REST API.

use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub struct FakeSubsonic {
    server: MockServer,
}

impl FakeSubsonic {
    pub async fn start() -> Self {
        Self {
            server: MockServer::start().await,
        }
    }

    pub fn url(&self) -> String {
        self.server.uri()
    }

    pub async fn expect_ping(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/ping"))
            .respond_with(ok_body(json!({})))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_artists(&self, artists: &[&str]) {
        let indexes: Vec<Value> = artists
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let letter = name
                    .chars()
                    .next()
                    .map(|c| c.to_ascii_uppercase().to_string())
                    .unwrap_or_else(|| "?".to_string());
                json!({
                    "name": letter,
                    "artist": [{
                        "id": format!("artist-{}", i),
                        "name": name,
                        "albumCount": 1
                    }]
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getArtists"))
            .respond_with(ok_body(json!({
                "artists": { "index": indexes }
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_random_songs(&self, songs: &[&str]) {
        let song_list: Vec<Value> = songs
            .iter()
            .enumerate()
            .map(|(i, title)| {
                json!({
                    "id": format!("song-{}", i),
                    "title": title,
                    "artist": "Test Artist",
                    "album": "Test Album",
                    "duration": 180,
                    "isDir": false
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getRandomSongs"))
            .respond_with(ok_body(json!({
                "randomSongs": { "song": song_list }
            })))
            .mount(&self.server)
            .await;
    }

    /// Random songs with explicit ids and ratings (`None` = unrated).
    pub async fn expect_random_rated(&self, songs: &[(&str, Option<u8>)]) {
        let song_list: Vec<Value> = songs
            .iter()
            .map(|(id, rating)| {
                let mut s = json!({
                    "id": id,
                    "title": id,
                    "artist": "Test Artist",
                    "album": "Test Album",
                    "duration": 180,
                    "isDir": false
                });
                if let Some(r) = rating {
                    s["userRating"] = json!(r);
                }
                s
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getRandomSongs"))
            .respond_with(ok_body(json!({
                "randomSongs": { "song": song_list }
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_starred(&self) {
        self.expect_starred_with(&[]).await;
    }

    pub async fn expect_starred_with(&self, songs: &[&str]) {
        let song_list: Vec<Value> = songs
            .iter()
            .enumerate()
            .map(|(i, title)| {
                json!({
                    "id": format!("starred-{}", i),
                    "title": title,
                    "starred": "2026-05-11T00:00:00Z",
                    "artist": "X",
                    "album": "Y"
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getStarred2"))
            .respond_with(ok_body(json!({
                "starred2": { "song": song_list }
            })))
            .mount(&self.server)
            .await;
    }

    /// Like `expect_starred_with` but holds the response for `delay_ms`, so a
    /// test can act (e.g. bump config_gen) while the refresh is mid-request.
    pub async fn expect_starred_with_delay(&self, songs: &[&str], delay_ms: u64) {
        let song_list: Vec<Value> = songs
            .iter()
            .enumerate()
            .map(|(i, title)| {
                json!({
                    "id": format!("starred-{}", i),
                    "title": title,
                    "starred": "2026-05-11T00:00:00Z",
                    "artist": "X",
                    "album": "Y"
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getStarred2"))
            .respond_with(
                ok_body(json!({ "starred2": { "song": song_list } }))
                    .set_delay(std::time::Duration::from_millis(delay_ms)),
            )
            .mount(&self.server)
            .await;
    }

    pub async fn expect_music_folders(&self, folders: &[(i64, &str)]) {
        let list: Vec<Value> = folders
            .iter()
            .map(|(id, name)| json!({ "id": id, "name": name }))
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getMusicFolders"))
            .respond_with(ok_body(json!({
                "musicFolders": { "musicFolder": list }
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_internet_radio_stations(&self, stations: &[(&str, &str, &str)]) {
        let list: Vec<Value> = stations
            .iter()
            .map(|(id, name, url)| {
                json!({ "id": id, "name": name, "streamUrl": url, "homePageUrl": "https://example.org" })
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getInternetRadioStations"))
            .respond_with(ok_body(json!({
                "internetRadioStations": { "internetRadioStation": list }
            })))
            .mount(&self.server)
            .await;
    }

    /// Mount a raw (non-Subsonic) audio endpoint whose response body only
    /// arrives after `delay_ms`, mimicking a live stream that never EOFs
    /// quickly. Returns the absolute URL.
    pub async fn expect_slow_stream(&self, path_str: &str, delay_ms: u64) -> String {
        Mock::given(method("GET"))
            .and(path(path_str))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_millis(delay_ms))
                    .set_body_bytes(vec![0u8; 1024]),
            )
            .mount(&self.server)
            .await;
        format!("{}{}", self.server.uri(), path_str)
    }

    pub async fn expect_playlists(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/getPlaylists"))
            .respond_with(ok_body(json!({
                "playlists": { "playlist": [] }
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_open_subsonic_extensions(&self, names: &[&str]) {
        let exts: Vec<Value> = names
            .iter()
            .map(|n| json!({ "name": n, "versions": [1] }))
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getOpenSubsonicExtensions"))
            .respond_with(ok_body(json!({ "openSubsonicExtensions": exts })))
            .mount(&self.server)
            .await;
    }

    /// `getLyricsBySongId` answering with these `structuredLyrics` entries.
    pub async fn expect_lyrics_by_song_id(&self, structured: Value) {
        Mock::given(method("GET"))
            .and(path("/rest/getLyricsBySongId"))
            .respond_with(ok_body(json!({
                "lyricsList": { "structuredLyrics": structured }
            })))
            .mount(&self.server)
            .await;
    }

    /// Legacy `getLyrics` answering with this plain text.
    pub async fn expect_legacy_lyrics(&self, value: &str) {
        Mock::given(method("GET"))
            .and(path("/rest/getLyrics"))
            .respond_with(ok_body(json!({ "lyrics": { "value": value } })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_scrobble(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/scrobble"))
            .respond_with(ok_body(json!({})))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_report_playback(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/reportPlayback"))
            .respond_with(ok_body(json!({})))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_create_playlist(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/createPlaylist"))
            .respond_with(ok_body(json!({})))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_update_playlist(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/updatePlaylist"))
            .respond_with(ok_body(json!({})))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_delete_playlist(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/deletePlaylist"))
            .respond_with(ok_body(json!({})))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_star(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/star"))
            .respond_with(ok_body(json!({})))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_set_rating(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/setRating"))
            .respond_with(ok_body(json!({})))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_unstar(&self) {
        Mock::given(method("GET"))
            .and(path("/rest/unstar"))
            .respond_with(ok_body(json!({})))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_search3(&self, artists: &[&str], albums: &[&str], songs: &[&str]) {
        let artist_list: Vec<Value> = artists
            .iter()
            .enumerate()
            .map(|(i, name)| json!({"id": format!("artist-{}", i), "name": name}))
            .collect();
        let album_list: Vec<Value> = albums
            .iter()
            .enumerate()
            .map(|(i, name)| json!({"id": format!("album-{}", i), "name": name}))
            .collect();
        let song_list: Vec<Value> = songs
            .iter()
            .enumerate()
            .map(|(i, title)| {
                json!({
                    "id": format!("song-{}", i),
                    "title": title,
                    "artist": "Test Artist",
                    "album": "Test Album"
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/search3"))
            .respond_with(ok_body(json!({
                "searchResult3": {
                    "artist": artist_list,
                    "album": album_list,
                    "song": song_list
                }
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_error(&self, endpoint: &str, code: i32, message: &str) {
        Mock::given(method("GET"))
            .and(path(format!("/rest/{}", endpoint)))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "subsonic-response": {
                    "status": "failed",
                    "version": "1.16.1",
                    "error": { "code": code, "message": message }
                }
            })))
            .mount(&self.server)
            .await;
    }

    /// Like `expect_error`, but answers only the first request; later ones fall to the other mocks.
    pub async fn expect_error_once(&self, endpoint: &str, code: i32, message: &str) {
        Mock::given(method("GET"))
            .and(path(format!("/rest/{}", endpoint)))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "subsonic-response": {
                    "status": "failed",
                    "version": "1.16.1",
                    "error": { "code": code, "message": message }
                }
            })))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&self.server)
            .await;
    }

    /// Answers only the first request with HTTP `status` and an HTML body (a proxy error page).
    pub async fn expect_status_once(&self, endpoint: &str, status: u16) {
        Mock::given(method("GET"))
            .and(path(format!("/rest/{}", endpoint)))
            .respond_with(ResponseTemplate::new(status).set_body_string("<html>Bad Gateway</html>"))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&self.server)
            .await;
    }

    /// A non-ok response that carries no `error` object, to exercise the
    /// fall-through path in the hand-rolled get_* handlers.
    pub async fn expect_failed_without_error(&self, endpoint: &str) {
        Mock::given(method("GET"))
            .and(path(format!("/rest/{}", endpoint)))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "subsonic-response": { "status": "failed", "version": "1.16.1" }
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_http_status(&self, endpoint: &str, status: u16) {
        Mock::given(method("GET"))
            .and(path(format!("/rest/{}", endpoint)))
            .respond_with(ResponseTemplate::new(status))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_get_artist(&self, id: &str, name: &str, albums: &[&str]) {
        let album_list: Vec<Value> = albums
            .iter()
            .enumerate()
            .map(|(i, n)| json!({"id": format!("alb-{}", i), "name": n, "artist": name, "artistId": id}))
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getArtist"))
            .and(wiremock::matchers::query_param("id", id))
            .respond_with(ok_body(json!({
                "artist": {"id": id, "name": name, "album": album_list}
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_get_album(&self, id: &str, name: &str, songs: &[&str]) {
        let song_list: Vec<Value> = songs
            .iter()
            .enumerate()
            .map(|(i, title)| {
                json!({
                    "id": format!("song-{}", i),
                    "title": title,
                    "artist": "Test Artist",
                    "album": name,
                    "duration": 180,
                    "isDir": false
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getAlbum"))
            .and(wiremock::matchers::query_param("id", id))
            .respond_with(ok_body(json!({
                "album": {
                    "id": id,
                    "name": name,
                    "song": song_list
                }
            })))
            .mount(&self.server)
            .await;
    }

    /// `getAlbum` whose songs carry explicit ids and ratings (`None` = unrated).
    pub async fn expect_get_album_rated(&self, id: &str, name: &str, songs: &[(&str, Option<u8>)]) {
        let song_list: Vec<Value> = songs
            .iter()
            .map(|(sid, rating)| {
                let mut s = json!({
                    "id": sid,
                    "title": sid,
                    "artist": "Test Artist",
                    "album": name,
                    "duration": 180,
                    "isDir": false
                });
                if let Some(r) = rating {
                    s["userRating"] = json!(r);
                }
                s
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getAlbum"))
            .and(wiremock::matchers::query_param("id", id))
            .respond_with(ok_body(json!({
                "album": { "id": id, "name": name, "song": song_list }
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_get_playlist(&self, id: &str, name: &str, songs: &[&str]) {
        let song_list: Vec<Value> = songs
            .iter()
            .enumerate()
            .map(|(i, title)| {
                json!({
                    "id": format!("song-{}", i),
                    "title": title,
                    "artist": "X",
                    "album": "Y",
                    "duration": 180
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getPlaylist"))
            .and(wiremock::matchers::query_param("id", id))
            .respond_with(ok_body(json!({
                "playlist": {
                    "id": id,
                    "name": name,
                    "entry": song_list
                }
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_get_cover_art(&self, id: &str, body: Vec<u8>) {
        Mock::given(method("GET"))
            .and(path("/rest/getCoverArt"))
            .and(wiremock::matchers::query_param("id", id))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(body)
                    .insert_header("content-type", "image/png"),
            )
            .mount(&self.server)
            .await;
    }

    pub async fn expect_get_playlists_with(&self, playlists: &[(&str, &str)]) {
        let pl_list: Vec<Value> = playlists
            .iter()
            .map(|(id, name)| {
                json!({
                    "id": id,
                    "name": name,
                    "songCount": 5,
                    "duration": 900
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getPlaylists"))
            .respond_with(ok_body(json!({
                "playlists": { "playlist": pl_list }
            })))
            .mount(&self.server)
            .await;
    }

    pub async fn expect_stream_for(&self, song_id: &str, body: Vec<u8>) {
        Mock::given(method("GET"))
            .and(path("/rest/stream"))
            .and(wiremock::matchers::query_param("id", song_id))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(body)
                    .insert_header("content-type", "audio/mpeg"),
            )
            .mount(&self.server)
            .await;
    }

    /// Answer `rest/stream` for `song_id` with `reply`, e.g. a refusal.
    pub async fn expect_stream_reply(&self, song_id: &str, reply: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path("/rest/stream"))
            .and(wiremock::matchers::query_param("id", song_id))
            .respond_with(reply)
            .mount(&self.server)
            .await;
    }

    /// Answer any GET on `path_str` with `reply`; returns the absolute URL.
    pub async fn expect_raw_reply(&self, path_str: &str, reply: ResponseTemplate) -> String {
        Mock::given(method("GET"))
            .and(path(path_str))
            .respond_with(reply)
            .mount(&self.server)
            .await;
        format!("{}{}", self.server.uri(), path_str)
    }

    /// How many `rest/stream` requests for `song_id` the server received.
    pub async fn stream_requests(&self, song_id: &str) -> usize {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| {
                r.url.path() == "/rest/stream"
                    && r.url.query_pairs().any(|(k, v)| k == "id" && v == song_id)
            })
            .count()
    }

    pub async fn expect_get_album_with_delay(
        &self,
        id: &str,
        name: &str,
        songs: &[&str],
        delay_ms: u64,
    ) {
        let song_list: Vec<Value> = songs
            .iter()
            .enumerate()
            .map(|(i, title)| json!({"id": format!("song-{}", i), "title": title, "album": name}))
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getAlbum"))
            .and(wiremock::matchers::query_param("id", id))
            .respond_with(
                ok_body(json!({"album": {"id": id, "name": name, "song": song_list}}))
                    .set_delay(std::time::Duration::from_millis(delay_ms)),
            )
            .mount(&self.server)
            .await;
    }

    /// Navidrome-shaped `getScanStatus`; `last_scan` = None models a plain Subsonic server.
    pub async fn expect_scan_status(
        &self,
        scanning: bool,
        count: i64,
        folder_count: i64,
        last_scan: Option<&str>,
    ) {
        let mut status = json!({"scanning": scanning, "count": count, "folderCount": folder_count});
        if let (Some(ts), Value::Object(obj)) = (last_scan, &mut status) {
            obj.insert("lastScan".into(), Value::String(ts.into()));
        }
        Mock::given(method("GET"))
            .and(path("/rest/getScanStatus"))
            .respond_with(ok_body(json!({ "scanStatus": status })))
            .mount(&self.server)
            .await;
    }

    /// Flat album list (`getAlbumList2`), one page for every offset.
    pub async fn expect_album_list2(&self, albums: &[(&str, &str)]) {
        let list: Vec<Value> = albums
            .iter()
            .map(|(id, name)| json!({"id": id, "name": name}))
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getAlbumList2"))
            .respond_with(ok_body(json!({ "albumList2": { "album": list } })))
            .mount(&self.server)
            .await;
    }

    /// Flat album list with release years, answered after `delay_ms`.
    pub async fn expect_album_list2_slow(&self, albums: &[(&str, &str, i32)], delay_ms: u64) {
        let list: Vec<Value> = albums
            .iter()
            .map(|(id, name, year)| json!({"id": id, "name": name, "year": year}))
            .collect();
        Mock::given(method("GET"))
            .and(path("/rest/getAlbumList2"))
            .respond_with(
                ok_body(json!({ "albumList2": { "album": list } }))
                    .set_delay(std::time::Duration::from_millis(delay_ms)),
            )
            .mount(&self.server)
            .await;
    }

    /// Cover art bytes answered after `delay_ms`.
    pub async fn expect_get_cover_art_slow(&self, id: &str, body: Vec<u8>, delay_ms: u64) {
        Mock::given(method("GET"))
            .and(path("/rest/getCoverArt"))
            .and(wiremock::matchers::query_param("id", id))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(body)
                    .insert_header("content-type", "image/png")
                    .set_delay(std::time::Duration::from_millis(delay_ms)),
            )
            .mount(&self.server)
            .await;
    }

    /// Drop every mounted mock and the request log, so a test can change what the server holds.
    pub async fn reset(&self) {
        self.server.reset().await;
    }

    pub async fn received_requests(&self) -> Vec<wiremock::Request> {
        self.server.received_requests().await.unwrap_or_default()
    }

    pub async fn request_count(&self, endpoint: &str) -> usize {
        let wanted = format!("/rest/{endpoint}");
        self.received_requests()
            .await
            .iter()
            .filter(|r| r.url.path() == wanted)
            .count()
    }
}

fn ok_body(extra: Value) -> ResponseTemplate {
    let mut response = serde_json::Map::new();
    response.insert("status".into(), Value::String("ok".into()));
    response.insert("version".into(), Value::String("1.16.1".into()));
    if let Value::Object(obj) = extra {
        for (k, v) in obj {
            response.insert(k, v);
        }
    }
    ResponseTemplate::new(200).set_body_json(json!({
        "subsonic-response": Value::Object(response)
    }))
}
