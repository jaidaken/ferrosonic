//! Exhaustive input_settings.rs: every field, every direction, both cava states.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ferrosonic::app::settings_rows::{SettingsField, SettingsRow, SettingsSection};
use ferrosonic::app::App;
use ferrosonic::cava_view::{CavaColors, CavaOption, CavaView, Orientation};
use ferrosonic::config::Switch;
use ferrosonic::config::{Config, RepeatMode};
use serial_test::serial;

type R = Result<(), Box<dyn std::error::Error>>;

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

struct AppFixture {
    app: App,
    _tempdir: tempfile::TempDir,
}

async fn build_app() -> Result<AppFixture, Box<dyn std::error::Error>> {
    let tempdir = testkit::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    // Keeps the developer's own cava config out of the test.
    std::env::set_var("XDG_CONFIG_HOME", tempdir.path());
    let mut config = Config::new();
    config.daemon = Switch::Off;
    let mut app = App::new(&config);
    app.handle_key(key(KeyCode::F(6))).await?;
    {
        let mut cs = app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected = SettingsField::Theme.into();
    }
    Ok(AppFixture {
        app,
        _tempdir: tempdir,
    })
}

#[tokio::test]
#[serial]
async fn up_stops_at_the_first_heading() -> R {
    let mut fx = build_app().await?;
    fx.app.handle_key(key(KeyCode::Up)).await?;
    fx.app.handle_key(key(KeyCode::Up)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.selected,
        SettingsRow::Section(SettingsSection::Display)
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn down_stops_at_max_field() -> R {
    let mut fx = build_app().await?;
    for _ in 0..20 {
        fx.app.handle_key(key(KeyCode::Down)).await?;
    }
    assert_eq!(
        fx.app.client_state.read().await.settings_state.selected,
        SettingsField::Notifications.into()
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn k_acts_as_up() -> R {
    let mut fx = build_app().await?;
    fx.app.handle_key(key(KeyCode::Down)).await?;
    fx.app.handle_key(key(KeyCode::Char('k'))).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.selected,
        SettingsField::Theme.into()
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn j_acts_as_down() -> R {
    let mut fx = build_app().await?;
    fx.app.handle_key(key(KeyCode::Char('j'))).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.selected,
        SettingsRow::Section(SettingsSection::Visualizer)
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn enter_toggles_cover_art_on_field_seven() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::CoverArt.into();
        cs.settings_state.cover_art = Switch::Off;
    }
    fx.app.handle_key(key(KeyCode::Enter)).await?;
    assert!(fx
        .app
        .client_state
        .read()
        .await
        .settings_state
        .cover_art
        .is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn enter_advances_cover_art_size() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::CoverArtSize.into();
        cs.settings_state.cover_art_size = 10;
    }
    fx.app.handle_key(key(KeyCode::Enter)).await?;
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .cover_art_size,
        12
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn left_arrow_reduces_cover_art_size() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::CoverArtSize.into();
        cs.settings_state.cover_art_size = 12;
    }
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .cover_art_size,
        10
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn left_at_min_cover_art_size_is_clamped_noop() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::CoverArtSize.into();
        cs.settings_state.cover_art_size = 8;
    }
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .cover_art_size,
        8
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn right_at_max_cover_art_size_is_clamped() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::CoverArtSize.into();
        cs.settings_state.cover_art_size = 24;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .cover_art_size,
        24
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn repeat_field_cycles_forward_with_right() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::Repeat.into();
        cs.settings_state.repeat_mode = RepeatMode::Off;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.repeat_mode,
        RepeatMode::One
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn repeat_field_cycles_backward_with_left() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::Repeat.into();
        cs.settings_state.repeat_mode = RepeatMode::Off;
    }
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.repeat_mode,
        RepeatMode::All
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn repeat_field_left_from_one_goes_to_off() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::Repeat.into();
        cs.settings_state.repeat_mode = RepeatMode::One;
    }
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.repeat_mode,
        RepeatMode::Off
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn repeat_field_left_from_all_goes_to_one() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::Repeat.into();
        cs.settings_state.repeat_mode = RepeatMode::All;
    }
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.repeat_mode,
        RepeatMode::One
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn auto_continue_field_ten_toggles() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::AutoContinue.into();
        cs.settings_state.auto_continue = Switch::Off;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(fx
        .app
        .client_state
        .read()
        .await
        .settings_state
        .auto_continue
        .is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn daemon_enabled_field_fifteen_toggles() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::Daemon.into();
        cs.settings_state.daemon_enabled = Switch::Off;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(fx
        .app
        .client_state
        .read()
        .await
        .settings_state
        .daemon_enabled
        .is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn queue_filter_field_fourteen_toggles() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::QueueFilter.into();
        assert!(cs.settings_state.queue_filter.is_on());
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(!fx
        .app
        .client_state
        .read()
        .await
        .settings_state
        .queue_filter
        .is_on());
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert!(fx
        .app
        .client_state
        .read()
        .await
        .settings_state
        .queue_filter
        .is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn notifications_field_sixteen_toggles() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::Notifications.into();
        cs.settings_state.notifications = Switch::On;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(!fx
        .app
        .client_state
        .read()
        .await
        .settings_state
        .notifications
        .is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn scrobble_field_eleven_toggles() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected = SettingsField::Scrobble.into();
        cs.settings_state.scrobble = Switch::Off;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(fx
        .app
        .client_state
        .read()
        .await
        .settings_state
        .scrobble
        .is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_field_one_toggles_when_cava_available() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected = SettingsField::Cava.into();
        cs.settings_state.cava_enabled = Switch::Off;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(fx
        .app
        .client_state
        .read()
        .await
        .settings_state
        .cava_enabled
        .is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_field_one_is_noop_when_cava_unavailable() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = false;
        cs.settings_state.selected = SettingsField::Cava.into();
        cs.settings_state.cava_enabled = Switch::Off;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(!fx
        .app
        .client_state
        .read()
        .await
        .settings_state
        .cava_enabled
        .is_on());
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_size_field_two_adjusts_when_available() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected = SettingsField::CavaSize.into();
        cs.settings_state.cava_size = 20;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.cava_size,
        25
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_size_clamps_at_minimum() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected = SettingsField::CavaSize.into();
        cs.settings_state.cava_size = 10;
    }
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.cava_size,
        10
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_size_clamps_at_max() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected = SettingsField::CavaSize.into();
        cs.settings_state.cava_size = 80;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.cava_size,
        80
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn unhandled_key_is_noop() -> R {
    let mut fx = build_app().await?;
    fx.app.handle_key(key(KeyCode::Insert)).await?;
    Ok(())
}

#[tokio::test]
#[serial]
async fn down_then_up_reverses() -> R {
    let mut fx = build_app().await?;
    fx.app.handle_key(key(KeyCode::Down)).await?;
    fx.app.handle_key(key(KeyCode::Down)).await?;
    fx.app.handle_key(key(KeyCode::Up)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.selected,
        SettingsRow::Section(SettingsSection::Visualizer)
    );
    Ok(())
}

async fn select_cava(fx: &AppFixture, field: SettingsField, view: CavaView, available: bool) {
    let mut cs = fx.app.client_state.write().await;
    cs.cava_available = available;
    cs.settings_state.selected = field.into();
    cs.settings_state.cava_view = view;
}

async fn view_of(fx: &AppFixture) -> CavaView {
    fx.app.client_state.read().await.settings_state.cava_view
}

#[tokio::test]
#[serial]
async fn cava_bands_step_by_eight_and_stop_at_both_ends() -> R {
    let mut fx = build_app().await?;
    let bands = SettingsField::CavaOption(CavaOption::Bands);
    select_cava(&fx, bands, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(view_of(&fx).await.bands, Some(8), "one step up from Auto");
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(view_of(&fx).await.bands, Some(16));
    for _ in 0..2 {
        fx.app.handle_key(key(KeyCode::Left)).await?;
    }
    assert_eq!(view_of(&fx).await.bands, Some(0), "Auto as an override");
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(view_of(&fx).await.bands, Some(0), "stops at the low end");

    let top = CavaView {
        bands: Some(256),
        ..CavaView::default()
    };
    select_cava(&fx, bands, top, true).await;
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(view_of(&fx).await.bands, Some(256), "stops at the high end");
    Ok(())
}

#[tokio::test]
#[serial]
async fn high_freq_stops_at_24_khz_and_delete_drops_the_override() -> R {
    let mut fx = build_app().await?;
    let high = SettingsField::CavaOption(CavaOption::HighFreq);
    let keep = CavaView {
        bands: Some(64),
        ..CavaView::default()
    };
    select_cava(&fx, high, keep, true).await;
    for _ in 0..6 {
        fx.app.handle_key(key(KeyCode::Right)).await?;
    }
    assert_eq!(view_of(&fx).await.high_hz, Some(24000));
    fx.app.handle_key(key(KeyCode::Delete)).await?;
    assert_eq!(view_of(&fx).await, keep, "only this option is reset");
    let saved = fx.app.daemon_state.read().await.config.cava_view();
    assert_eq!(saved, keep, "the reset is saved");

    select_cava(&fx, SettingsField::Repeat, keep, true).await;
    let before = fx.app.client_state.read().await.settings_state.repeat_mode;
    fx.app.handle_key(key(KeyCode::Delete)).await?;
    let after = fx.app.client_state.read().await.settings_state.repeat_mode;
    assert_eq!(after, before, "other settings have nothing to reset");
    Ok(())
}

#[tokio::test]
#[serial]
async fn the_first_step_starts_from_the_users_cava_config() -> R {
    let mut fx = build_app().await?;
    let high = SettingsField::CavaOption(CavaOption::HighFreq);
    select_cava(&fx, high, CavaView::default(), true).await;
    let cava_dir = fx._tempdir.path().join("cava");
    std::fs::create_dir_all(&cava_dir)?;
    ferrosonic::io_util::atomic_write_bytes(
        &cava_dir.join("config"),
        b"[general]\nhigher_cutoff_freq = 9000\nframerate = 30\n",
    )?;
    fx.app.handle_key(key(KeyCode::Right)).await?;
    let view = view_of(&fx).await;
    assert_eq!(view.high_hz, Some(10000));
    assert_eq!(
        view,
        CavaView {
            high_hz: Some(10000),
            ..CavaView::default()
        },
        "one change overrides one option"
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn axes_lock_the_options_they_dictate() -> R {
    let mut fx = build_app().await?;
    let axes = CavaView {
        axes: true,
        orientation: Some(Orientation::Top),
        ..CavaView::default()
    };
    for opt in [
        CavaOption::Orientation,
        CavaOption::Stereo,
        CavaOption::Reverse,
    ] {
        select_cava(&fx, SettingsField::CavaOption(opt), axes, true).await;
        fx.app.handle_key(key(KeyCode::Right)).await?;
        assert_eq!(view_of(&fx).await, axes, "{opt:?}");
    }
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_axes_and_colors_change() -> R {
    let mut fx = build_app().await?;
    select_cava(&fx, SettingsField::CavaAxes, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Enter)).await?;
    assert!(view_of(&fx).await.axes);
    let note = {
        let cs = fx.app.client_state.read().await;
        cs.notification.as_ref().map(|n| n.message.clone())
    };
    assert_eq!(note.as_deref(), Some("Cava Axes: On"));

    select_cava(&fx, SettingsField::CavaColors, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(view_of(&fx).await.colors, CavaColors::Theme);
    fx.app.handle_key(key(KeyCode::Left)).await?;
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(view_of(&fx).await.colors, CavaColors::Cava);
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_fields_are_noops_when_cava_unavailable() -> R {
    let mut fx = build_app().await?;
    for field in SettingsSection::Visualizer.fields() {
        select_cava(&fx, field, CavaView::default(), false).await;
        fx.app.handle_key(key(KeyCode::Right)).await?;
        assert_eq!(view_of(&fx).await, CavaView::default(), "{field:?}");
    }
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_heading_opens_and_closes_its_section() -> R {
    let mut fx = build_app().await?;
    let cava_row = SettingsRow::Field(SettingsField::Cava);
    fx.app.handle_key(key(KeyCode::Down)).await?;
    assert!(!rows(&fx).await.contains(&cava_row), "closed at first");
    fx.app.handle_key(key(KeyCode::Enter)).await?;
    assert!(rows(&fx).await.contains(&cava_row));
    fx.app.handle_key(key(KeyCode::Down)).await?;
    assert_eq!(
        fx.app.client_state.read().await.settings_state.selected,
        cava_row
    );
    fx.app.handle_key(key(KeyCode::Up)).await?;
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert!(!rows(&fx).await.contains(&cava_row));
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert!(!rows(&fx).await.contains(&cava_row), "Left never opens");
    Ok(())
}

async fn rows(fx: &AppFixture) -> Vec<SettingsRow> {
    fx.app.client_state.read().await.settings_state.rows()
}
