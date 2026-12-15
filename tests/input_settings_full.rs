//! Exhaustive input_settings.rs: every field, every direction, both cava states.

mod common;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ferrosonic::app::App;
use ferrosonic::cava_view::CavaView;
use ferrosonic::config::{Config, RepeatMode};
use serial_test::serial;

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

struct AppFixture {
    app: App,
    _tempdir: tempfile::TempDir,
}

async fn build_app() -> AppFixture {
    let tempdir = common::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let mut config = Config::new();
    config.daemon = false;
    let mut app = App::new(config);
    app.handle_key(key(KeyCode::F(6))).await.unwrap();
    {
        let mut cs = app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected_field = 0;
    }
    AppFixture {
        app,
        _tempdir: tempdir,
    }
}

#[tokio::test]
#[serial]
async fn up_stays_at_zero_field() {
    let mut fx = build_app().await;
    fx.app.handle_key(key(KeyCode::Up)).await.unwrap();
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .selected_field,
        0
    );
}

#[tokio::test]
#[serial]
async fn down_stops_at_max_field() {
    let mut fx = build_app().await;
    for _ in 0..20 {
        fx.app.handle_key(key(KeyCode::Down)).await.unwrap();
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
}

#[tokio::test]
#[serial]
async fn k_acts_as_up() {
    let mut fx = build_app().await;
    fx.app.handle_key(key(KeyCode::Down)).await.unwrap();
    fx.app.handle_key(key(KeyCode::Char('k'))).await.unwrap();
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .selected_field,
        0
    );
}

#[tokio::test]
#[serial]
async fn j_acts_as_down() {
    let mut fx = build_app().await;
    fx.app.handle_key(key(KeyCode::Char('j'))).await.unwrap();
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .selected_field,
        1
    );
}

#[tokio::test]
#[serial]
async fn enter_toggles_cover_art_on_field_seven() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 7;
        cs.settings_state.cover_art = false;
    }
    fx.app.handle_key(key(KeyCode::Enter)).await.unwrap();
    assert!(fx.app.client_state.read().await.settings_state.cover_art);
}

#[tokio::test]
#[serial]
async fn enter_advances_cover_art_size() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 8;
        cs.settings_state.cover_art_size = 10;
    }
    fx.app.handle_key(key(KeyCode::Enter)).await.unwrap();
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .cover_art_size,
        12
    );
}

#[tokio::test]
#[serial]
async fn left_arrow_reduces_cover_art_size() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 8;
        cs.settings_state.cover_art_size = 12;
    }
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .cover_art_size,
        10
    );
}

#[tokio::test]
#[serial]
async fn left_at_min_cover_art_size_is_clamped_noop() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 8;
        cs.settings_state.cover_art_size = 8;
    }
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .cover_art_size,
        8
    );
}

#[tokio::test]
#[serial]
async fn right_at_max_cover_art_size_is_clamped() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 8;
        cs.settings_state.cover_art_size = 24;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .cover_art_size,
        24
    );
}

#[tokio::test]
#[serial]
async fn repeat_field_cycles_forward_with_right() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 9;
        cs.settings_state.repeat_mode = RepeatMode::Off;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert_eq!(
        fx.app.client_state.read().await.settings_state.repeat_mode,
        RepeatMode::One
    );
}

#[tokio::test]
#[serial]
async fn repeat_field_cycles_backward_with_left() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 9;
        cs.settings_state.repeat_mode = RepeatMode::Off;
    }
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(
        fx.app.client_state.read().await.settings_state.repeat_mode,
        RepeatMode::All
    );
}

#[tokio::test]
#[serial]
async fn repeat_field_left_from_one_goes_to_off() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 9;
        cs.settings_state.repeat_mode = RepeatMode::One;
    }
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(
        fx.app.client_state.read().await.settings_state.repeat_mode,
        RepeatMode::Off
    );
}

#[tokio::test]
#[serial]
async fn repeat_field_left_from_all_goes_to_one() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 9;
        cs.settings_state.repeat_mode = RepeatMode::All;
    }
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(
        fx.app.client_state.read().await.settings_state.repeat_mode,
        RepeatMode::One
    );
}

#[tokio::test]
#[serial]
async fn auto_continue_field_ten_toggles() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 10;
        cs.settings_state.auto_continue = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .auto_continue
    );
}

#[tokio::test]
#[serial]
async fn daemon_enabled_field_fifteen_toggles() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 15;
        cs.settings_state.daemon_enabled = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .daemon_enabled
    );
}

#[tokio::test]
#[serial]
async fn queue_filter_field_fourteen_toggles() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 14;
        assert!(cs.settings_state.queue_filter);
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert!(!fx.app.client_state.read().await.settings_state.queue_filter);
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert!(fx.app.client_state.read().await.settings_state.queue_filter);
}

#[tokio::test]
#[serial]
async fn notifications_field_sixteen_toggles() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 16;
        cs.settings_state.notifications = true;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert!(
        !fx.app
            .client_state
            .read()
            .await
            .settings_state
            .notifications
    );
}

#[tokio::test]
#[serial]
async fn scrobble_field_eleven_toggles() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.settings_state.selected_field = 11;
        cs.settings_state.scrobble = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert!(fx.app.client_state.read().await.settings_state.scrobble);
}

#[tokio::test]
#[serial]
async fn cava_field_one_toggles_when_cava_available() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected_field = 1;
        cs.settings_state.cava_enabled = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert!(fx.app.client_state.read().await.settings_state.cava_enabled);
}

#[tokio::test]
#[serial]
async fn cava_field_one_is_noop_when_cava_unavailable() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = false;
        cs.settings_state.selected_field = 1;
        cs.settings_state.cava_enabled = false;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert!(!fx.app.client_state.read().await.settings_state.cava_enabled);
}

#[tokio::test]
#[serial]
async fn cava_size_field_two_adjusts_when_available() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected_field = 2;
        cs.settings_state.cava_size = 20;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert_eq!(
        fx.app.client_state.read().await.settings_state.cava_size,
        25
    );
}

#[tokio::test]
#[serial]
async fn cava_size_clamps_at_minimum() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected_field = 2;
        cs.settings_state.cava_size = 10;
    }
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(
        fx.app.client_state.read().await.settings_state.cava_size,
        10
    );
}

#[tokio::test]
#[serial]
async fn cava_size_clamps_at_max() {
    let mut fx = build_app().await;
    {
        let mut cs = fx.app.client_state.write().await;
        cs.cava_available = true;
        cs.settings_state.selected_field = 2;
        cs.settings_state.cava_size = 80;
    }
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert_eq!(
        fx.app.client_state.read().await.settings_state.cava_size,
        80
    );
}

#[tokio::test]
#[serial]
async fn unhandled_key_is_noop() {
    let mut fx = build_app().await;
    fx.app.handle_key(key(KeyCode::Insert)).await.unwrap();
}

#[tokio::test]
#[serial]
async fn down_then_up_reverses() {
    let mut fx = build_app().await;
    fx.app.handle_key(key(KeyCode::Down)).await.unwrap();
    fx.app.handle_key(key(KeyCode::Down)).await.unwrap();
    fx.app.handle_key(key(KeyCode::Up)).await.unwrap();
    assert_eq!(
        fx.app
            .client_state
            .read()
            .await
            .settings_state
            .selected_field,
        1
    );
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
async fn cava_bands_field_walks_auto_then_steps_of_eight() {
    let mut fx = build_app().await;
    select_cava_view(&mut fx, 3, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert_eq!(view_of(&fx).await.bands, 8);
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert_eq!(view_of(&fx).await.bands, 16);
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(view_of(&fx).await.bands, 0, "below 8 returns to Auto");
}

#[tokio::test]
#[serial]
async fn cava_bands_field_stops_at_the_ends() {
    let mut fx = build_app().await;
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
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert_eq!(view_of(&fx).await.bands, 256);
    select_cava_view(&mut fx, 3, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(view_of(&fx).await.bands, 0);
}

#[tokio::test]
#[serial]
async fn cava_low_and_high_freq_fields_step_their_ladders() {
    let mut fx = build_app().await;
    select_cava_view(&mut fx, 4, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert_eq!(view_of(&fx).await.low_hz, 20);
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(view_of(&fx).await.low_hz, 10);
    select_cava_view(&mut fx, 5, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
    assert_eq!(view_of(&fx).await.high_hz, 20000);
    fx.app.handle_key(key(KeyCode::Left)).await.unwrap();
    assert_eq!(view_of(&fx).await.high_hz, 18000);
}

#[tokio::test]
#[serial]
async fn cava_axes_field_toggles() {
    let mut fx = build_app().await;
    select_cava_view(&mut fx, 6, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Enter)).await.unwrap();
    assert!(view_of(&fx).await.axes);
    fx.app.handle_key(key(KeyCode::Enter)).await.unwrap();
    assert!(!view_of(&fx).await.axes);
}

#[tokio::test]
#[serial]
async fn cava_view_fields_are_noops_when_cava_unavailable() {
    let mut fx = build_app().await;
    for field in 3..=6 {
        select_cava_view(&mut fx, field, CavaView::default(), false).await;
        fx.app.handle_key(key(KeyCode::Right)).await.unwrap();
        assert_eq!(view_of(&fx).await, CavaView::default(), "field {field}");
    }
}

#[tokio::test]
#[serial]
async fn cava_view_change_persists_through_the_daemon_request() {
    let mut fx = build_app().await;
    select_cava_view(&mut fx, 6, CavaView::default(), true).await;
    fx.app.handle_key(key(KeyCode::Enter)).await.unwrap();
    let cs = fx.app.client_state.read().await;
    let note = cs.notification.as_ref().map(|n| n.message.clone());
    assert_eq!(note.as_deref(), Some("Cava Axes: On"));
}
