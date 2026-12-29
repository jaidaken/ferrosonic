//! End-to-end event loop driven by ChannelEventSource + TestBackend.

use ferrosonic::config::Switch;
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ferrosonic::app::event_source::ChannelEventSource;
use ferrosonic::app::state::Page;
use ferrosonic::app::App;
use ferrosonic::config::Config;
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use serial_test::serial;

type R = Result<(), Box<dyn std::error::Error>>;

fn key_event(code: KeyCode) -> Event {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    Event::Key(k)
}

struct AppFixture {
    app: App,
    _tempdir: tempfile::TempDir,
}

async fn build_app() -> AppFixture {
    let tempdir = testkit::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let mut config = Config::new();
    config.daemon = Switch::Off;
    let app = App::new(&config);
    AppFixture {
        app,
        _tempdir: tempdir,
    }
}

#[tokio::test]
#[serial]
async fn loop_terminates_when_q_event_arrives() -> R {
    let mut fx = build_app().await;
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend)?;
    let (tx, mut source) = ChannelEventSource::new();
    tx.send(key_event(KeyCode::Char('q'))).await?;

    tokio::time::timeout(
        Duration::from_secs(2),
        fx.app.run_with_source(&mut terminal, &mut source),
    )
    .await??;

    assert!(fx.app.should_quit().await);
    Ok(())
}

#[tokio::test]
#[serial]
async fn loop_processes_f_key_before_quit() -> R {
    let mut fx = build_app().await;
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend)?;
    let (tx, mut source) = ChannelEventSource::new();
    tx.send(key_event(KeyCode::F(2))).await?;
    tx.send(key_event(KeyCode::Char('q'))).await?;

    tokio::time::timeout(
        Duration::from_secs(2),
        fx.app.run_with_source(&mut terminal, &mut source),
    )
    .await??;

    let cs = fx.app.client_state.read().await;
    assert_eq!(
        cs.page,
        Page::Queue,
        "F2 must switch to Queue before q quits"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn loop_handles_multiple_navigation_events() -> R {
    let mut fx = build_app().await;
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend)?;
    let (tx, mut source) = ChannelEventSource::new();
    tx.send(key_event(KeyCode::F(6))).await?;
    tx.send(key_event(KeyCode::Down)).await?;
    tx.send(key_event(KeyCode::Down)).await?;
    tx.send(key_event(KeyCode::Char('q'))).await?;

    tokio::time::timeout(
        Duration::from_secs(2),
        fx.app.run_with_source(&mut terminal, &mut source),
    )
    .await??;

    let cs = fx.app.client_state.read().await;
    assert_eq!(cs.page, Page::Settings);
    assert_ne!(
        cs.settings_state.selected,
        ferrosonic::app::settings_rows::SettingsField::Theme.into()
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn loop_redraws_each_tick() -> R {
    let mut fx = build_app().await;
    let backend = TestBackend::new(40, 10);
    let mut terminal = Terminal::new(backend)?;
    let (tx, mut source) = ChannelEventSource::new();
    tx.send(key_event(KeyCode::Char('q'))).await?;

    fx.app.run_with_source(&mut terminal, &mut source).await?;

    let buf = terminal.backend().buffer();
    let total_cells = buf.area.width as usize * buf.area.height as usize;
    let non_empty = (0..buf.area.height)
        .flat_map(|y| (0..buf.area.width).map(move |x| (x, y)))
        .filter(|(x, y)| buf[(*x, *y)].symbol() != " ")
        .count();
    assert!(
        non_empty > 0,
        "loop must render something into the buffer; got {} of {} non-empty",
        non_empty,
        total_cells
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn loop_returns_ok_when_quit_via_state_flag() -> R {
    let mut fx = build_app().await;
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend)?;
    let (_tx, mut source) = ChannelEventSource::new();
    {
        let mut cs = fx.app.client_state.write().await;
        cs.should_quit = true;
    }
    fx.app.run_with_source(&mut terminal, &mut source).await?;
    assert!(fx.app.should_quit().await);
    Ok(())
}

/// Event source standing in for crossterm reading a closed terminal: `next` never returns.
struct StuckSource;

#[async_trait::async_trait]
impl ferrosonic::app::event_source::EventSource for StuckSource {
    async fn next(&mut self, _timeout: Duration) -> Option<Event> {
        std::future::pending().await
    }
}

#[tokio::test]
#[serial]
async fn loop_ends_on_quit_request_while_the_source_never_returns(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut fx = build_app().await;
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend)?;
    let cs = fx.app.client_state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        cs.write().await.request_quit();
    });

    tokio::time::timeout(
        Duration::from_secs(2),
        fx.app.run_with_source(&mut terminal, &mut StuckSource),
    )
    .await??;

    assert!(fx.app.should_quit().await);
    Ok(())
}

/// `TestBackend` that refuses a cursor-position query, like a terminal that never answers DSR.
struct NoCursorQueryBackend(TestBackend);

fn never<T>(e: std::convert::Infallible) -> T {
    match e {}
}

impl ratatui::backend::Backend for NoCursorQueryBackend {
    type Error = std::io::Error;

    fn draw<'a, I>(&mut self, content: I) -> std::io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        self.0.draw(content).map_err(never)
    }

    fn hide_cursor(&mut self) -> std::io::Result<()> {
        self.0.hide_cursor().map_err(never)
    }

    fn show_cursor(&mut self) -> std::io::Result<()> {
        self.0.show_cursor().map_err(never)
    }

    fn get_cursor_position(&mut self) -> std::io::Result<ratatui::layout::Position> {
        Err(std::io::Error::other("cursor position query"))
    }

    fn set_cursor_position<P: Into<ratatui::layout::Position>>(
        &mut self,
        position: P,
    ) -> std::io::Result<()> {
        self.0.set_cursor_position(position).map_err(never)
    }

    fn clear(&mut self) -> std::io::Result<()> {
        self.0.clear().map_err(never)
    }

    fn clear_region(&mut self, clear_type: ratatui::backend::ClearType) -> std::io::Result<()> {
        self.0.clear_region(clear_type).map_err(never)
    }

    fn size(&self) -> std::io::Result<ratatui::layout::Size> {
        self.0.size().map_err(never)
    }

    fn window_size(&mut self) -> std::io::Result<ratatui::backend::WindowSize> {
        self.0.window_size().map_err(never)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush().map_err(never)
    }
}

#[tokio::test]
#[serial]
async fn resize_repaints_the_whole_screen_without_a_cursor_query(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut fx = build_app().await;
    let mut terminal = Terminal::new(NoCursorQueryBackend(TestBackend::new(80, 24)))?;
    let (tx, mut source) = ChannelEventSource::new();
    tx.send(Event::Resize(80, 24)).await?;
    tx.send(key_event(KeyCode::Char('q'))).await?;

    tokio::time::timeout(
        Duration::from_secs(2),
        fx.app.run_with_source(&mut terminal, &mut source),
    )
    .await??;

    let mut fresh = Terminal::new(TestBackend::new(80, 24))?;
    fx.app.draw_once(&mut fresh).await?;
    assert_eq!(
        terminal.backend().0.buffer(),
        fresh.backend().buffer(),
        "the frame after a resize clear must repaint every cell"
    );
    Ok(())
}
