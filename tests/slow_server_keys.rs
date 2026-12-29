//! A slow music server never holds the keys, and a late answer never undoes a newer choice.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ferrosonic::app::event_source::ChannelEventSource;
use ferrosonic::app::page_state::LibraryView;
use ferrosonic::app::state::{Page, SharedClientState};
use ferrosonic::app::App;
use ferrosonic::config::Config;
use ferrosonic::ipc::client::DaemonClient;
use ferrosonic::ipc::frame::{read_frame, write_frame, Frame};
use ferrosonic::ipc::protocol::{DaemonEvent, DaemonRequest, DaemonResponse, IpcError};
use ferrosonic::ipc::server::serve;
use ferrosonic::subsonic::models::{Album, Child, Playlist};
use ratatui::{backend::TestBackend, layout::Rect, Terminal};
use serial_test::serial;
use testkit::{song, TestDaemon};
use tokio::sync::{broadcast, mpsc, watch};

type R = Result<(), Box<dyn std::error::Error>>;

/// Answers a load only after the test opens its gate; the song is named after the ID.
struct GatedClient {
    sent: Mutex<Vec<DaemonRequest>>,
    gates: Mutex<HashMap<String, watch::Sender<bool>>>,
    fail_edits: bool,
    events: broadcast::Sender<DaemonEvent>,
}

impl GatedClient {
    fn new(closed: &[&str], fail_edits: bool) -> Arc<Self> {
        let gate = |id: &&str| ((*id).to_string(), watch::channel(false).0);
        Arc::new(Self {
            sent: Mutex::default(),
            gates: Mutex::new(closed.iter().map(gate).collect()),
            fail_edits,
            events: broadcast::channel(4).0,
        })
    }

    fn open(&self, id: &str) {
        self.gates.lock().unwrap()[id].send_replace(true);
    }

    async fn pass(&self, id: &str) {
        let gate = self.gates.lock().unwrap().get(id).map(|g| g.subscribe());
        if let Some(mut gate) = gate {
            gate.wait_for(|open| *open).await.unwrap();
        }
    }

    fn sent(&self) -> Vec<DaemonRequest> {
        self.sent.lock().unwrap().clone()
    }

    /// First song of every queue replacement, in order.
    fn played(&self) -> Vec<String> {
        let sent = self.sent().into_iter();
        sent.filter_map(|r| match r {
            DaemonRequest::EnqueueSongs { songs, .. } => Some(songs[0].id.clone()),
            _ => None,
        })
        .collect()
    }
}

#[async_trait::async_trait]
impl DaemonClient for GatedClient {
    async fn request(&self, req: DaemonRequest) -> Result<DaemonResponse, IpcError> {
        self.sent.lock().unwrap().push(req.clone());
        match req {
            DaemonRequest::LoadAlbum(id) => {
                self.pass(&id).await;
                Ok(DaemonResponse::AlbumSongs(vec![song(&id, &id)]))
            }
            DaemonRequest::LoadPlaylist(id) => {
                self.pass(&id).await;
                Ok(DaemonResponse::PlaylistSongs(vec![song(&id, &id)]))
            }
            DaemonRequest::AddSongToPlaylist { playlist_id, .. } => {
                Ok(DaemonResponse::PlaylistSongs(vec![song(&playlist_id, "")]))
            }
            DaemonRequest::UpdateServerConfig { .. } => {
                self.pass("save").await;
                Ok(DaemonResponse::Ok)
            }
            DaemonRequest::RemovePlaylistSong { .. } | DaemonRequest::ReorderPlaylist { .. } => {
                self.pass("edit").await;
                if self.fail_edits {
                    return Err(IpcError::Daemon("refused".into()));
                }
                Ok(DaemonResponse::Ok)
            }
            _ => Ok(DaemonResponse::Ok),
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<DaemonEvent> {
        self.events.subscribe()
    }
}

/// An app whose event loop runs in the background.
struct Running {
    keys: mpsc::Sender<Event>,
    client: SharedClientState,
    looping: tokio::task::JoinHandle<()>,
}

impl Running {
    fn start(mut app: App) -> Self {
        let client = app.client_state.clone();
        let (keys, mut source) = ChannelEventSource::new();
        let looping = tokio::spawn(async move {
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
            app.run_with_source(&mut terminal, &mut source)
                .await
                .unwrap();
        });
        Self {
            keys,
            client,
            looping,
        }
    }

    async fn press(&self, code: KeyCode) {
        let key = Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
        self.keys.send(key).await.unwrap();
    }
}

async fn eventually(what: &str, check: impl AsyncFn() -> bool) {
    for _ in 0..500 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never: {what}");
}

/// Long enough for a wrong late answer to show.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(200)).await;
}

fn app(client: Arc<GatedClient>, page: Page) -> App {
    let app = App::with_remote_client(client, Config::new());
    app.client_state.try_write().unwrap().page = page;
    app
}

fn album_app(client: Arc<GatedClient>) -> App {
    let app = app(client, Page::Library);
    {
        let mut cs = app.client_state.try_write().unwrap();
        cs.artists.view = LibraryView::AlbumList;
        cs.artists.albums = ["a", "b", "c"]
            .map(|id| Album {
                id: id.into(),
                name: id.into(),
                artist: None,
                artist_id: None,
                cover_art: None,
                song_count: None,
                original_release_date: None,
                duration: None,
                year: None,
                genre: None,
            })
            .into();
        cs.artists.album_selected = Some(0);
    }
    app
}

fn playlist_app(client: Arc<GatedClient>, songs: &[&str]) -> App {
    let app = app(client, Page::Playlists);
    app.daemon_state.try_write().unwrap().library.playlists = ["shown", "other"]
        .map(|id| Playlist {
            id: id.into(),
            name: id.into(),
            owner: None,
            song_count: None,
            duration: None,
            cover_art: None,
            public: None,
            comment: None,
        })
        .into();
    {
        let mut cs = app.client_state.try_write().unwrap();
        cs.playlists.selected_playlist = Some(0);
        cs.playlists.loaded = Some("shown".into());
        cs.playlists.songs = songs.iter().map(|id| song(id, id)).collect();
    }
    app
}

fn ids(songs: &[Child]) -> Vec<&str> {
    songs.iter().map(|s| s.id.as_str()).collect()
}

#[tokio::test]
#[serial]
async fn a_slow_server_save_gives_the_keys_back() -> R {
    let _dir = testkit::tempdir();
    let client = GatedClient::new(&["save"], false);
    let app = app(client.clone(), Page::Server);
    {
        let mut cs = app.client_state.write().await;
        cs.server_state.base_url = "http://127.0.0.1:9".into();
        cs.server_state.selected_field = 4;
    }
    let run = Running::start(app);
    run.press(KeyCode::Enter).await;
    eventually("save sent", async || !client.sent().is_empty()).await;
    run.press(KeyCode::Up).await;
    eventually("the next key works", async || {
        run.client.read().await.server_state.selected_field == 3
    })
    .await;
    let status = || async { run.client.read().await.server_state.status.clone() };
    assert_eq!(status().await.as_deref(), Some("Saving..."));
    client.open("save");
    eventually("the result shows", async || {
        status().await.is_some_and(|s| s.starts_with("Connected"))
    })
    .await;
    // Quit works too while a load hangs.
    run.press(KeyCode::Char('q')).await;
    tokio::time::timeout(Duration::from_secs(5), run.looping).await??;
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_late_album_does_not_replace_the_one_under_the_cursor() {
    let _dir = testkit::tempdir();
    let client = GatedClient::new(&["b", "c"], false);
    let run = Running::start(album_app(client.clone()));
    run.press(KeyCode::Down).await;
    run.press(KeyCode::Down).await;
    eventually("both loads run", async || client.sent().len() == 2).await;
    client.open("c");
    eventually("c shows", async || {
        ids(&run.client.read().await.artists.songs) == ["c"]
    })
    .await;
    client.open("b");
    settle().await;
    assert_eq!(ids(&run.client.read().await.artists.songs), ["c"]);
}

#[tokio::test]
#[serial]
async fn a_late_album_does_not_replace_what_plays() {
    let _dir = testkit::tempdir();
    let client = GatedClient::new(&["a"], false);
    let run = Running::start(album_app(client.clone()));
    run.press(KeyCode::Enter).await;
    run.press(KeyCode::Down).await;
    run.press(KeyCode::Enter).await;
    eventually("b plays", async || client.played() == ["b"]).await;
    client.open("a");
    settle().await;
    assert_eq!(client.played(), ["b"]);
}

#[tokio::test]
#[serial]
async fn a_song_edit_changes_the_playlist_in_the_pane_not_the_highlighted_one() -> R {
    let _dir = testkit::tempdir();
    let client = GatedClient::new(&[], false);
    let mut app = playlist_app(client.clone(), &["s0", "s1"]);
    for code in [KeyCode::Down, KeyCode::Tab, KeyCode::Char('J')] {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
            .await?;
    }
    app.client_state.write().await.playlists.selected_song = Some(0);
    app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE))
        .await?;
    let edited: Vec<String> = client
        .sent()
        .into_iter()
        .filter_map(|r| match r {
            DaemonRequest::RemovePlaylistSong { playlist_id, .. }
            | DaemonRequest::ReorderPlaylist { playlist_id, .. } => Some(playlist_id),
            _ => None,
        })
        .collect();
    assert!(!edited.is_empty());
    assert!(edited.iter().all(|id| id == "shown"), "{edited:?}");
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_playlist_edit_waits_for_the_one_before_and_a_failed_one_is_undone() {
    let _dir = testkit::tempdir();
    let client = GatedClient::new(&["edit"], true);
    let app = playlist_app(client.clone(), &["s0", "s1", "s2"]);
    {
        let mut cs = app.client_state.write().await;
        cs.playlists.focus = 1;
        cs.playlists.selected_song = Some(0);
    }
    let run = Running::start(app);
    run.press(KeyCode::Char('d')).await;
    run.press(KeyCode::Char('d')).await;
    eventually("the second edit is refused", async || {
        let cs = run.client.read().await;
        cs.notification
            .as_ref()
            .is_some_and(|n| n.message.contains("not saved yet"))
    })
    .await;
    assert_eq!(client.sent().len(), 1);
    client.open("edit");
    // The server refused the edit, so the pane shows its list again.
    eventually("the pane is reloaded", async || {
        ids(&run.client.read().await.playlists.songs) == ["shown"]
    })
    .await;
}

#[tokio::test]
#[serial]
async fn refresh_without_a_server_says_why_nothing_happens() -> R {
    let _dir = testkit::tempdir();
    let client = GatedClient::new(&[], false);
    let mut app = app(client.clone(), Page::Queue);
    app.handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL))
        .await?;
    let cs = app.client_state.read().await;
    let told = cs.notification.as_ref().ok_or("no message")?;
    assert!(told.is_error && told.message.contains("No server configured"));
    assert!(client.sent().is_empty());
    Ok(())
}

#[tokio::test]
#[serial]
async fn the_daemon_answers_playback_while_the_music_server_hangs() -> R {
    let td = TestDaemon::new().await;
    // Accepts connections and never answers.
    let hung = std::net::TcpListener::bind("127.0.0.1:0")?;
    let path = td.config_dir.path().join("slow.sock");
    let (core, at) = (td.core.clone(), path.clone());
    let server = tokio::spawn(async move { serve(core, &at).await });
    let mut stream = loop {
        if let Ok(s) = tokio::net::UnixStream::connect(&path).await {
            break s;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let test = DaemonRequest::TestServerConnection {
        base_url: format!("http://{}", hung.local_addr()?),
        username: "u".into(),
        password: "p".into(),
    };
    for (id, req) in [(1, test), (2, DaemonRequest::SetVolume(33))] {
        write_frame(&mut stream, &Frame::Request { id, req }).await?;
    }
    let first = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match read_frame(&mut stream).await {
                Ok(Frame::Response { id, .. }) => break id,
                Ok(_) => {}
                Err(e) => panic!("{e}"),
            }
        }
    })
    .await?;
    assert_eq!(first, 2);
    server.abort();
    Ok(())
}

#[tokio::test]
#[serial]
async fn an_added_song_shows_in_the_open_playlist_so_a_move_keeps_it() -> R {
    let _dir = testkit::tempdir();
    let client = GatedClient::new(&[], false);
    let mut app = playlist_app(client.clone(), &["s0", "s1"]);
    app.client_state
        .write()
        .await
        .open_playlist_picker(song("new", "new"));
    app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .await?;
    // The stand-in server answers a playlist load with one song named after the playlist.
    let cs = app.client_state.read().await;
    assert_eq!(ids(&cs.playlists.songs), ["shown"]);
    Ok(())
}

#[tokio::test]
#[serial]
async fn the_mouse_acts_on_the_album_list_that_is_on_screen() -> R {
    let _dir = testkit::tempdir();
    let client = GatedClient::new(&[], false);
    let mut app = album_app(client.clone());
    app.client_state.write().await.layout.content_left = Some(Rect::new(0, 1, 20, 10));
    let mouse = |kind| MouseEvent {
        kind,
        column: 3,
        row: 3,
        modifiers: KeyModifiers::NONE,
    };
    app.client_state.write().await.layout.content = Rect::new(0, 1, 40, 10);
    app.handle_mouse(mouse(MouseEventKind::ScrollDown)).await?;
    let selected = app.client_state.read().await.artists.album_selected;
    assert_eq!(selected, Some(1), "the wheel moves one album down");
    app.client_state.write().await.artists.album_selected = Some(0);
    let click = mouse(MouseEventKind::Down(MouseButton::Left));
    app.handle_mouse(click).await?;
    let selected = app.client_state.read().await.artists.album_selected;
    assert_eq!(selected, Some(1), "row 3 holds the second album");
    app.handle_mouse(click).await?;
    assert_eq!(client.played(), ["b"], "a double click plays it");
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_client_that_leaves_lets_the_idle_daemon_exit() -> R {
    let td = TestDaemon::new().await;
    let path = td.config_dir.path().join("idle.sock");
    let (core, at) = (td.core.clone(), path.clone());
    let server = tokio::spawn(async move { serve(core, &at).await });
    eventually("the daemon listens", async || path.exists()).await;
    let stream = tokio::net::UnixStream::connect(&path).await?;
    eventually("the client counts", async || {
        !td.core.is_idle_for_exit().await
    })
    .await;
    drop(stream);
    eventually("the daemon is idle again", async || {
        td.core.is_idle_for_exit().await
    })
    .await;
    server.abort();
    Ok(())
}

#[tokio::test]
#[serial]
async fn enter_opens_the_highlighted_playlist() -> R {
    let _dir = testkit::tempdir();
    let client = GatedClient::new(&[], false);
    let mut app = playlist_app(client.clone(), &["s0"]);
    for code in [KeyCode::Down, KeyCode::Enter] {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
            .await?;
    }
    let cs = app.client_state.read().await;
    assert_eq!(ids(&cs.playlists.songs), ["other"]);
    assert_eq!(cs.playlists.loaded.as_deref(), Some("other"));
    assert_eq!(cs.playlists.focus, 1);
    Ok(())
}
