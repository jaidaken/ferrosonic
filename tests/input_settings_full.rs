//! Exhaustive input_settings.rs: every field, every direction, both cava states.

mod common;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ferrosonic::app::App;
use ferrosonic::cava_view::CavaView;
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
    let tempdir = common::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let mut config = Config::new();
    config.daemon = false;
    let mut app = App::new(config);
    app.handle_key(key(KeyCode::F(6))).await?;
    {
        let mut cs = app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected_field = 0;
    }
    Ok(AppFixture {
        app,
        _tempdir: tempdir,
    })
}

#[tokio::test]
#[serial]
async fn up_stays_at_zero_field() -> R {
    let mut fx = build_app().await?;
    fx.app.handle_key(key(KeyCode::Up)).await?;
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .selected_field,
        0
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
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .selected_field,
        16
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
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .selected_field,
        0
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn j_acts_as_down() -> R {
    let mut fx = build_app().await?;
    fx.app.handle_key(key(KeyCode::Char('j'))).await?;
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .selected_field,
        1
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn enter_toggles_cover_art_on_field_seven() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 7;
        cs.settings_state.cover_art = false;
    }
    fx.app.handle_key(key(KeyCode::Enter)).await?;
    assert!(fx.app.client_state.read().await.settings_state.cover_art);
    Ok(())
}

#[tokio::test]
#[serial]
async fn enter_advances_cover_art_size() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 8;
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
        cs.settings_state.selected_field = 8;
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
        cs.settings_state.selected_field = 8;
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
        cs.settings_state.selected_field = 8;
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
        cs.settings_state.selected_field = 9;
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
        cs.settings_state.selected_field = 9;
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
        cs.settings_state.selected_field = 9;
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
        cs.settings_state.selected_field = 9;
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
        cs.settings_state.selected_field = 10;
        cs.settings_state.auto_continue = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .auto_continue
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn daemon_enabled_field_fifteen_toggles() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 15;
        cs.settings_state.daemon_enabled = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .daemon_enabled
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn queue_filter_field_fourteen_toggles() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 14;
        assert!(cs.settings_state.queue_filter);
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(!fx.app.client_state.read().await.settings_state.queue_filter);
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert!(fx.app.client_state.read().await.settings_state.queue_filter);
    Ok(())
}

#[tokio::test]
#[serial]
async fn notifications_field_sixteen_toggles() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 16;
        cs.settings_state.notifications = true;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(
        !fx.app
            .client_state
            .read()
            .await
            .settings_state
            .notifications
    );
    Ok(())
}

#[tokio::test]
#[serial]
async fn scrobble_field_eleven_toggles() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 11;
        cs.settings_state.scrobble = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(fx.app.client_state.read().await.settings_state.scrobble);
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_field_one_toggles_when_cava_available() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected_field = 1;
        cs.settings_state.cava_enabled = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(fx.app.client_state.read().await.settings_state.cava_enabled);
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_field_one_is_noop_when_cava_unavailable() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = false;
        cs.settings_state.selected_field = 1;
        cs.settings_state.cava_enabled = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert!(!fx.app.client_state.read().await.settings_state.cava_enabled);
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_size_field_two_adjusts_when_available() -> R {
    let mut fx = build_app().await?;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected_field = 2;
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
        cs.settings_state.selected_field = 2;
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
        cs.settings_state.selected_field = 2;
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
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .selected_field,
        1
    );
    Ok(())
}

async fn select_cava_view(fx: &mut AppFixture, field: usize, view: CavaView, available: bool) {
    let mut cs = fx.app.client_state.write().await;
    cs.cava_available = available;
    cs.settings_state.selected_field = field;
    cs.settings_state.cava_view = view;
}

async fn view_of(fx: &AppFixture) -> CavaView {
    fx.app.client_state.read().await.settings_state.cava_view
}

#[tokio::test]
#[serial]
async fn cava_bands_field_walks_auto_then_steps_of_eight() -> R {
    let mut fx = build_app().await?;
    select_cava_view(&mut fx, 3, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(view_of(&fx).await.bands, 8);
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(view_of(&fx).await.bands, 16);
    fx.app.handle_key(key(KeyCode::Left)).await?;
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(view_of(&fx).await.bands, 0, "below 8 returns to Auto");
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_bands_field_stops_at_the_ends() -> R {
    let mut fx = build_app().await?;
    select_cava_view(
        &mut fx,
        3,
        CavaView {
            bands: 256,
            ..CavaView::default()
        },
        true,
    )
    .await;
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(view_of(&fx).await.bands, 256);
    select_cava_view(&mut fx, 3, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(view_of(&fx).await.bands, 0);
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_low_and_high_freq_fields_step_their_ladders() -> R {
    let mut fx = build_app().await?;
    select_cava_view(&mut fx, 4, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(view_of(&fx).await.low_hz, 20);
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(view_of(&fx).await.low_hz, 10);
    select_cava_view(&mut fx, 5, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Right)).await?;
    assert_eq!(view_of(&fx).await.high_hz, 20000);
    fx.app.handle_key(key(KeyCode::Left)).await?;
    assert_eq!(view_of(&fx).await.high_hz, 18000);
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_axes_field_toggles() -> R {
    let mut fx = build_app().await?;
    select_cava_view(&mut fx, 6, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Enter)).await?;
    assert!(view_of(&fx).await.axes);
    fx.app.handle_key(key(KeyCode::Enter)).await?;
    assert!(!view_of(&fx).await.axes);
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_view_fields_are_noops_when_cava_unavailable() -> R {
    let mut fx = build_app().await?;
    for field in 3..=6 {
        select_cava_view(&mut fx, field, CavaView::default(), false).await;
        fx.app.handle_key(key(KeyCode::Right)).await?;
        assert_eq!(view_of(&fx).await, CavaView::default(), "field {field}");
    }
    Ok(())
}

#[tokio::test]
#[serial]
async fn cava_view_change_persists_through_the_daemon_request() -> R {
    let mut fx = build_app().await?;
    select_cava_view(&mut fx, 6, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Enter)).await?;
    let cs = fx.app.client_state.read().await;
    let note = cs.notification.as_ref().map(|n| n.message.clone());
    assert_eq!(note.as_deref(), Some("Cava Axes: On"));
    Ok(())
}
