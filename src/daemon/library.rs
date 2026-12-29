//! Daemon-side cache of Subsonic library data.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::subsonic::models::{Album, Artist, Child, Playlist};

/// Max artists whose album lists stay cached.
pub const ALBUMS_CACHE_CAP: usize = 50;
/// Max albums whose song lists stay cached.
pub const ALBUM_SONGS_CACHE_CAP: usize = 100;
/// Max playlists whose song lists stay cached.
pub const PLAYLIST_SONGS_CACHE_CAP: usize = 50;
/// Max cover art images held in memory.
pub const COVER_ART_CACHE_CAP: usize = 64;

/// True LRU cache: most-recently-used end is the back of `order`. The
/// previous `HashMap::keys().next()` eviction was randomized and
/// thrashed hot keys.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LruCache<V> {
    map: HashMap<String, V>,
    order: VecDeque<String>,
}

impl<V: Clone> LruCache<V> {
    /// Empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }
    /// Drop every entry.
    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
    /// Look up `key`. Returns `None` on miss; on hit, promotes the entry to MRU end before returning a borrow.
    ///
    /// ```
    /// use ferrosonic::daemon::library::LruCache;
    /// let mut c: LruCache<i32> = LruCache::new();
    /// assert!(c.get("missing").is_none());
    /// c.insert("k".to_string(), 7, 4);
    /// assert_eq!(c.get("k").copied(), Some(7));
    /// ```
    pub fn get(&mut self, key: &str) -> Option<&V> {
        if !self.map.contains_key(key) {
            return None;
        }
        // Touch to MRU end. Linear scan is fine for the small caps
        // used in this codebase (50-100).
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            if let Some(k) = self.order.remove(pos) {
                self.order.push_back(k);
            }
        }
        self.map.get(key)
    }
    /// Insert `key=val` bounded by `cap`. If `key` already exists the value is replaced and the entry promoted to MRU. If inserting would exceed `cap`, evicts least-recently-used entries first.
    ///
    /// ```
    /// use ferrosonic::daemon::library::LruCache;
    /// let mut c: LruCache<i32> = LruCache::new();
    /// c.insert("a".to_string(), 1, 2);
    /// c.insert("b".to_string(), 2, 2);
    /// c.insert("c".to_string(), 3, 2);
    /// assert!(c.get("a").is_none(), "a should be evicted by cap=2");
    /// assert_eq!(c.get("b").copied(), Some(2));
    /// assert_eq!(c.get("c").copied(), Some(3));
    /// assert_eq!(c.len(), 2);
    /// ```
    pub fn insert(&mut self, key: String, val: V, cap: usize) {
        if self.map.contains_key(&key) {
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                if let Some(k) = self.order.remove(pos) {
                    self.order.push_back(k);
                }
            }
            self.map.insert(key, val);
            return;
        }
        while self.map.len() >= cap {
            if let Some(evict) = self.order.pop_front() {
                self.map.remove(&evict);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, val);
    }
    /// Number of resident entries. Always equals `order.len()`.
    ///
    /// ```
    /// use ferrosonic::daemon::library::LruCache;
    /// let mut c: LruCache<()> = LruCache::new();
    /// assert_eq!(c.len(), 0);
    /// c.insert("x".to_string(), (), 4);
    /// assert_eq!(c.len(), 1);
    /// ```
    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether the cache holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Compatibility shim while the rest of the codebase still uses a
/// bare `HashMap`. New code should use `LruCache` directly.
pub fn cache_insert<V, S: std::hash::BuildHasher>(
    map: &mut HashMap<String, V, S>,
    order: &mut VecDeque<String>,
    key: String,
    val: V,
    cap: usize,
) {
    if let Some(slot) = map.get_mut(&key) {
        *slot = val;
        if let Some(pos) = order.iter().position(|k| k == &key) {
            if let Some(k) = order.remove(pos) {
                order.push_back(k);
            }
        }
        return;
    }
    while map.len() >= cap {
        if let Some(evict) = order.pop_front() {
            map.remove(&evict);
        } else {
            break;
        }
    }
    order.push_back(key.clone());
    map.insert(key, val);
}

/// All library data fetched from the Subsonic server, with bounded caches.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryCache {
    /// Starred songs in server order.
    pub starred_songs: Vec<Child>,
    /// O(1) lookup index over `starred_songs`. Rebuild via
    /// `rebuild_starred_index` after mutating `starred_songs`.
    #[serde(default)]
    pub starred_ids: HashSet<String>,
    /// Latest random-songs batch.
    pub random_songs: Vec<Child>,
    /// Full artist index.
    pub artists: Vec<Artist>,
    /// Album lists keyed by artist ID.
    pub albums_cache: HashMap<String, Vec<Album>>,
    /// LRU order for `albums_cache`, least-recent first.
    #[serde(default)]
    pub albums_cache_order: VecDeque<String>,
    /// Song lists keyed by album ID.
    pub album_songs_cache: HashMap<String, Vec<Child>>,
    /// LRU order for `album_songs_cache`, least-recent first.
    #[serde(default)]
    pub album_songs_cache_order: VecDeque<String>,
    /// All playlists visible to the account.
    pub playlists: Vec<Playlist>,
    /// Server libraries (music folders) for the library selector.
    #[serde(default)]
    pub music_folders: Vec<crate::subsonic::models::MusicFolder>,
    /// Song lists keyed by playlist ID.
    pub playlist_songs_cache: HashMap<String, Vec<Child>>,
    /// LRU order for `playlist_songs_cache`, least-recent first.
    #[serde(default)]
    pub playlist_songs_cache_order: VecDeque<String>,
    /// Internet radio stations as synthetic `Child` entries (see
    /// `Child::from_radio_station`); fetched on demand for the Quick Play page.
    #[serde(default)]
    pub radio_stations: Vec<Child>,
}

impl LibraryCache {
    /// Rebuild `starred_ids` from `starred_songs`. Call after any
    /// mutation to `starred_songs` so `song_is_starred` stays correct.
    pub fn rebuild_starred_index(&mut self) {
        self.starred_ids = self
            .starred_songs
            .iter()
            .filter(|s| s.starred.is_some())
            .map(|s| s.id.clone())
            .collect();
    }
}

impl LibraryCache {
    /// Cache an artist's albums.
    pub(crate) fn cache_albums(
        &mut self,
        artist_id: String,
        list: Vec<crate::subsonic::models::Album>,
    ) {
        cache_insert(
            &mut self.albums_cache,
            &mut self.albums_cache_order,
            artist_id,
            list,
            ALBUMS_CACHE_CAP,
        );
    }

    /// Cache an album's songs.
    pub(crate) fn cache_album_songs(
        &mut self,
        album_id: String,
        list: Vec<crate::subsonic::models::Child>,
    ) {
        cache_insert(
            &mut self.album_songs_cache,
            &mut self.album_songs_cache_order,
            album_id,
            list,
            ALBUM_SONGS_CACHE_CAP,
        );
    }

    /// Cache a playlist's songs.
    pub(crate) fn cache_playlist_songs(
        &mut self,
        playlist_id: String,
        list: Vec<crate::subsonic::models::Child>,
    ) {
        cache_insert(
            &mut self.playlist_songs_cache,
            &mut self.playlist_songs_cache_order,
            playlist_id,
            list,
            PLAYLIST_SONGS_CACHE_CAP,
        );
    }
}
