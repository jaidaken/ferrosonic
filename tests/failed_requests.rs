//! A request or save that fails is reported, undone on screen, and never ends the session.

use ferrosonic::config::Switch;
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ferrosonic::app::event_source::ChannelEventSource;
use ferrosonic::app::settings_rows::SettingsSection;
use ferrosonic::app::App;
use ferrosonic::config::Config;
use ferrosonic::io_util::atomic_write_bytes;
use ratatui::{backend::TestBackend, Terminal};
use serial_test::serial;
use testkit::TestDaemon;

type R = Result<(), Box<dyn std::error::Error>>;

fn press(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// Point the config directory below a plain file, so every save fails.
fn break_saves(dir: &std::path::Path) -> R {
    let file = dir.join("plain-file");
    atomic_write_bytes(&file, b"x")?;
    std::env::set_var("FERROSONIC_CONFIG_DIR", file.join("sub"));
    Ok(())
}

fn local_app() -> App {
    let mut config = Config::new();
    config.daemon = Switch::Off;
    App::new(&config)
}

async fn note(app: &App) -> String {
    let cs = app.client_state.read().await;
    cs.notification
        .as_ref()
        .map_or_else(String::new, |n| n.message.clone())
}

#[tokio::test]
#[serial]
async fn every_setting_goes_back_when_its_save_fails() -> R {
    let dir = testkit::tempdir();
    std::env::set_var("XDG_CONFIG_HOME", dir.path());
    break_saves(dir.path())?;
    let mut app = local_app();
    app.load_and_apply_themes().await;
    app.handle_event(press(KeyCode::F(6))).await?;
    app.client_state.write().await.cava_available = true;
    for section in SettingsSection::ALL {
        for field in section.fields() {
            app.client_state.write().await.settings_state.selected = field.into();
            let before = format!("{:?}", app.client_state.read().await.settings_state);
            let saved = format!("{:?}", app.daemon_state.read().await.config);
            app.handle_event(press(KeyCode::Right)).await?;
            assert!(note(&app).await.starts_with("Not saved: "), "{field:?}");
            let after = format!("{:?}", app.client_state.read().await.settings_state);
            assert_eq!(after, before, "{field:?} stays changed on screen");
            let kept = format!("{:?}", app.daemon_state.read().await.config);
            assert_eq!(kept, saved, "{field:?} stays changed in the daemon");
        }
    }
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_failed_request_does_not_end_the_session() -> R {
    let dir = testkit::tempdir();
    break_saves(dir.path())?;
    let mut app = local_app();
    let mut terminal = Terminal::new(TestBackend::new(80, 24))?;
    let (tx, mut source) = ChannelEventSource::new();
    let client_state = app.client_state.clone();
    let keys = async {
        tx.send(press(KeyCode::Char('-'))).await?;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let cs = client_state.read().await;
        let shown = cs.notification.as_ref().is_some_and(|n| n.is_error);
        drop(cs);
        tx.send(press(KeyCode::F(2))).await?;
        tx.send(press(KeyCode::Char('q'))).await?;
        Ok::<bool, Box<dyn std::error::Error>>(shown)
    };
    let (shown, ran) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(keys, app.run_with_source(&mut terminal, &mut source))
    })
    .await?;
    ran?;
    assert!(shown?, "the failure is on screen");
    let cs = app.client_state.read().await;
    assert_eq!(
        cs.page,
        ferrosonic::app::state::Page::Queue,
        "keys after the failure still work"
    );
    drop(cs);
    assert_eq!(
        app.daemon_state.read().await.config.volume,
        99,
        "the volume mpv plays at is the one shown"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn repeat_goes_back_when_its_save_fails() -> R {
    let dir = testkit::tempdir();
    break_saves(dir.path())?;
    let mut app = local_app();
    let before = app.client_state.read().await.settings_state.repeat_mode;
    app.handle_event(press(KeyCode::Char('r'))).await?;
    let cs = app.client_state.read().await;
    assert_eq!(cs.settings_state.repeat_mode, before);
    assert!(cs.notification.as_ref().is_some_and(|n| n.is_error));
    Ok(())
}

#[test]
#[serial]
fn an_environment_password_is_never_saved() -> R {
    let dir = testkit::tempdir();
    let path = dir.path().join("config.toml");
    for (inline, kept) in [
        ("", None),
        ("Password = \"from-file\"\n", Some("from-file")),
    ] {
        atomic_write_bytes(
            &path,
            format!("BaseURL = \"https://x\"\n{inline}").as_bytes(),
        )?;
        std::env::set_var("FERROSONIC_PASSWORD", "from-env");
        let loaded = Config::load_from_file(&path);
        std::env::remove_var("FERROSONIC_PASSWORD");
        let config = loaded?;
        assert_eq!(config.password_str(), "from-env");
        config.save_to_file(&path)?;
        let written = std::fs::read_to_string(&path)?;
        assert!(!written.contains("from-env"), "{written}");
        assert_eq!(written.contains("Password ="), kept.is_some(), "{written}");
        assert!(written.contains(kept.unwrap_or_default()), "{written}");
    }
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_server_save_keeps_the_environment_password_out_of_the_file() -> R {
    let td = TestDaemon::new().await;
    {
        let mut state = td.state.write().await;
        state.config.password = "from-env".into();
        state.config.env_shadowed_password = Some(ferrosonic::secret::Secret::new());
    }
    td.core
        .update_server_config("http://127.0.0.1:9", "new-user", &"from-env".into())
        .await?;
    let path = ferrosonic::config::paths::config_file().ok_or("no config path")?;
    let written = std::fs::read_to_string(path)?;
    assert!(written.contains("new-user"), "{written}");
    assert!(!written.contains("from-env"), "{written}");
    assert_eq!(td.state.read().await.config.password_str(), "from-env");
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_rejected_server_url_changes_nothing() {
    let td = TestDaemon::new().await;
    let before = format!("{:?}", td.state.read().await.config);
    let saved = td
        .core
        .update_server_config("not a url", "someone", &"pw".into())
        .await;
    assert!(saved.is_err());
    assert_eq!(format!("{:?}", td.state.read().await.config), before);
}

#[test]
fn axes_stay_inside_a_pane_narrower_than_their_gutter() {
    use ferrosonic::app::state::{CavaColor, CavaRow, CavaSpan};
    use ferrosonic::cava_user::CavaUserConfig;
    use ferrosonic::cava_view::CavaView;
    use ratatui::{buffer::Buffer, layout::Rect, style::Color, widgets::Widget};
    let rows = vec![CavaRow {
        spans: vec![CavaSpan {
            text: "##".into(),
            fg: CavaColor::Default,
            bg: CavaColor::Default,
        }],
    }];
    let view = CavaView {
        axes: true,
        ..CavaView::default()
    };
    let mut buf = Buffer::empty(Rect::new(0, 0, 12, 3));
    ferrosonic::ui::CavaWidget::new(&rows)
        .with_view(view.resolve(&CavaUserConfig::default()), Color::Gray)
        .render(Rect::new(0, 0, 2, 3), &mut buf);
    for y in 0..3 {
        for x in 2..12 {
            assert_eq!(buf[(x, y)].symbol(), " ", "spill at {x},{y}");
        }
    }
}
