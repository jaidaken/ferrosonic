//! The user's own cava config, end to end: read, refused, and accepted by a real cava.

use ferrosonic::config::Switch;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ferrosonic::app::event_source::ChannelEventSource;
use ferrosonic::app::settings_rows::SettingsField;
use ferrosonic::app::App;
use ferrosonic::cava_view::{CavaOption, CavaView};
use ferrosonic::config::Config;
use ferrosonic::io_util::atomic_write_bytes;
use ratatui::{backend::TestBackend, Terminal};
use serial_test::serial;

type R = Result<(), Box<dyn std::error::Error>>;

fn press(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn write_user_config(home: &Path, text: &str) -> R {
    std::fs::create_dir_all(home.join("cava"))?;
    atomic_write_bytes(&home.join("cava/config"), text.as_bytes())?;
    std::env::set_var("XDG_CONFIG_HOME", home);
    Ok(())
}

async fn app(home: &Path, view: CavaView) -> App {
    std::env::set_var("FERROSONIC_CONFIG_DIR", home.join("ferrosonic"));
    let mut config = Config::new();
    config.daemon = Switch::Off;
    config.cava_overrides = view;
    let app = App::new(&config);
    let mut cs = app.client_state.write().await;
    cs.cava_available = true;
    cs.settings_state.selected = SettingsField::Cava.into();
    drop(cs);
    app
}

/// Turn cava on from Settings and run the event loop until it draws, then for `settle`. Returns the
/// last problem reported, noted when it appears: a notification leaves the screen after 2 s.
async fn run_cava(
    app: &mut App,
    settle: Duration,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let mut terminal = Terminal::new(TestBackend::new(80, 24))?;
    let (tx, mut source) = ChannelEventSource::new();
    let client_state = app.client_state.clone();
    let keys = async {
        tx.send(press(KeyCode::F(6))).await?;
        tx.send(press(KeyCode::Right)).await?;
        // Bounded wait for the first frame or report; a loaded machine is slow.
        let first_by = Instant::now() + Duration::from_secs(10);
        let mut settled_at = None;
        let mut problem = None;
        while settled_at.unwrap_or(first_by) > Instant::now() {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let cs = client_state.read().await;
            if let Some(n) = cs.notification.as_ref().filter(|n| n.is_error) {
                problem = Some(n.message.clone());
            }
            if settled_at.is_none() && (problem.is_some() || !cs.cava_screen.is_empty()) {
                settled_at = Some(Instant::now() + settle);
            }
        }
        tx.send(press(KeyCode::Char('q'))).await?;
        Ok::<Option<String>, Box<dyn std::error::Error>>(problem)
    };
    let (sent, ran) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(keys, app.run_with_source(&mut terminal, &mut source))
    })
    .await?;
    app.stop_cava();
    ran?;
    sent
}

async fn screen_text(app: &App) -> String {
    let cs = app.client_state.read().await;
    cs.cava_screen
        .iter()
        .flat_map(|row| row.spans.iter().map(|s| s.text.as_str()))
        .collect()
}

#[tokio::test]
#[serial]
async fn a_refused_cava_config_is_reported_and_cava_restarts_without_it() -> R {
    let home = testkit::tempdir();
    let path = fake_cava(
        home.path(),
        "#!/bin/sh\nif grep -q 'not ini' \"$2\"; then echo 'syntax error'; exit 1; fi\necho BARS\nexec sleep 20\n",
    )?;
    write_user_config(home.path(), "[general]\nframerate = 30\nnot ini\n")?;

    let mut app = app(home.path(), CavaView::default()).await;
    let ran = run_cava(&mut app, Duration::from_millis(1500)).await;
    std::env::set_var("PATH", path);
    assert_eq!(
        ran?.as_deref(),
        Some("Your cava config was ignored: syntax error")
    );
    assert!(screen_text(&app).await.contains("BARS"), "cava runs again");
    let cs = app.client_state.read().await;
    assert_eq!(
        cs.settings_state.cava_option_text(CavaOption::Framerate),
        "60 fps (default)",
        "Settings stops showing the refused values"
    );
    Ok(())
}

/// Put a fake `cava` first on PATH; returns the old PATH to restore.
fn fake_cava(home: &Path, script: &str) -> Result<String, Box<dyn std::error::Error>> {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin)?;
    let fake = bin.join("cava");
    atomic_write_bytes(&fake, script.as_bytes())?;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755))?;
    let path = std::env::var("PATH")?;
    std::env::set_var("PATH", format!("{}:{path}", bin.display()));
    Ok(path)
}

#[tokio::test]
#[serial]
async fn a_cava_that_always_fails_does_not_blame_the_users_config() -> R {
    let home = testkit::tempdir();
    let path = fake_cava(home.path(), "#!/bin/sh\necho 'no audio'\nexit 1\n")?;
    write_user_config(home.path(), "[general]\nframerate = 30\n")?;
    let mut app = app(home.path(), CavaView::default()).await;
    let ran = run_cava(&mut app, Duration::from_millis(1500)).await;
    std::env::set_var("PATH", path);
    assert_eq!(ran?.as_deref(), Some("Cava exited: no audio"));

    // The next key press reads the config again, because it was never at fault.
    app.handle_event(press(KeyCode::Down)).await?;
    let cs = app.client_state.read().await;
    assert_eq!(
        cs.settings_state.cava_option_text(CavaOption::Framerate),
        "30 fps (cava config)"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_step_starts_from_the_cava_config_as_it_is_now() -> R {
    let home = testkit::tempdir();
    write_user_config(home.path(), "[general]\nframerate = 30\n")?;
    let mut app = app(home.path(), CavaView::default()).await;
    app.handle_event(press(KeyCode::F(6))).await?;
    app.client_state.write().await.settings_state.selected =
        SettingsField::CavaOption(CavaOption::Framerate).into();
    write_user_config(home.path(), "[general]\nframerate = 90\n")?;
    app.handle_event(press(KeyCode::Right)).await?;
    let view = app.client_state.read().await.settings_state.cava_view;
    assert_eq!(view.framerate, Some(120));
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_real_cava_accepts_every_orientation_channel_and_axes_combination() -> R {
    if std::process::Command::new("cava")
        .arg("-v")
        .output()
        .is_err()
    {
        eprintln!("skipping: cava binary not available");
        return Ok(());
    }
    let home = testkit::tempdir();
    // Control: a config cava does refuse must show up within the same wait.
    write_user_config(home.path(), "[color]\ntheme = 'missing'\n")?;
    let mut refused = app(home.path(), CavaView::default()).await;
    let problem = run_cava(&mut refused, Duration::from_millis(250)).await?;
    assert!(problem.is_some(), "a refused config must be reported");

    write_user_config(
        home.path(),
        "[general]\nframerate = 30\nbar_width = 3\nbar_spacing = 1\n[input]\nmethod = fifo\nsource = /dev/zero\n[output]\nchannels = stereo\nmethod = raw\n",
    )?;
    for orientation in 0..=5 {
        for (stereo, axes) in [(false, false), (true, false), (true, true)] {
            for bands in [None, Some(256)] {
                let mut view = CavaView {
                    stereo: Some(stereo),
                    axes,
                    bands,
                    high_hz: Some(24000),
                    ..CavaView::default()
                };
                view.set(CavaOption::Orientation, Some(orientation));
                let mut app = app(home.path(), view).await;
                let problem = run_cava(&mut app, Duration::from_millis(250)).await?;
                assert_eq!(problem, None, "{view:?}");
                assert!(!screen_text(&app).await.is_empty(), "{view:?} drew nothing");
            }
        }
    }
    Ok(())
}

#[tokio::test]
#[serial]
async fn the_old_bars_stay_until_the_new_cava_draws_and_a_burst_restarts_it_once() -> R {
    let home = testkit::tempdir();
    let starts = home.path().join("starts");
    let path = fake_cava(
        home.path(),
        &format!(
            "#!/bin/sh\necho x >> '{}'\nn=$(grep -c x '{}')\nprintf '\\033[2J'\nsleep 0.6\necho BARS$n\nexec sleep 20\n",
            starts.display(),
            starts.display()
        ),
    )?;
    let mut app = app(home.path(), CavaView::default()).await;
    app.client_state.write().await.settings_state.selected = SettingsField::CavaSize.into();
    let client_state = app.client_state.clone();
    let mut terminal = Terminal::new(TestBackend::new(80, 24))?;
    let (tx, mut source) = ChannelEventSource::new();
    let shown = || async {
        let cs = client_state.read().await;
        let spans = cs.cava_screen.iter().flat_map(|row| &row.spans);
        spans.map(|s| s.text.as_str()).collect::<String>()
    };
    let keys = async {
        tx.send(press(KeyCode::F(6))).await?;
        client_state.write().await.settings_state.cava_enabled = Switch::On;
        tx.send(press(KeyCode::Right)).await?;
        let by = Instant::now() + Duration::from_secs(10);
        while !shown().await.contains("BARS1") && Instant::now() < by {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        for _ in 0..5 {
            tx.send(press(KeyCode::Right)).await?;
        }
        let mut seen = Vec::new();
        while !shown().await.contains("BARS2") && Instant::now() < by {
            seen.push(shown().await);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let last = shown().await;
        tx.send(press(KeyCode::Char('q'))).await?;
        Ok::<_, Box<dyn std::error::Error>>((seen, last))
    };
    let (seen, ran) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(keys, app.run_with_source(&mut terminal, &mut source))
    })
    .await?;
    app.stop_cava();
    std::env::set_var("PATH", path);
    ran?;
    let (seen, last) = seen?;
    assert!(last.contains("BARS2"), "{last:?}");
    assert!(seen.iter().all(|s| s.contains("BARS1")), "an empty pane");
    assert_eq!(std::fs::read_to_string(&starts)?.lines().count(), 2);
    Ok(())
}
