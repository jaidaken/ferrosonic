//! cava config generation + lifecycle tests.

mod common;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ferrosonic::app::cava_pipe::generate_cava_config;
use ferrosonic::app::App;
use ferrosonic::cava_view::{band_layout, CavaView};
use ferrosonic::config::Config;
use serial_test::serial;

fn cfg_for(g: &[String; 8], h: &[String; 8], view: CavaView, plot_w: u16) -> String {
    generate_cava_config(g, h, view, band_layout(plot_w, view.bands))
}

fn plain_cfg(view: CavaView, plot_w: u16) -> String {
    let z: [String; 8] = std::array::from_fn(|_| "#000000".into());
    cfg_for(&z, &z, view, plot_w)
}

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

#[test]
fn generate_cava_config_contains_all_eight_gradients() {
    let g: [String; 8] = std::array::from_fn(|i| format!("#aabb{:02x}", i));
    let h: [String; 8] = std::array::from_fn(|i| format!("#1122{:02x}", i));
    let cfg = cfg_for(&g, &h, CavaView::default(), 80);
    for color in &g {
        assert!(
            cfg.contains(color),
            "vertical gradient missing color: {}",
            color
        );
    }
    for color in &h {
        assert!(
            cfg.contains(color),
            "horizontal gradient missing color: {}",
            color
        );
    }
}

#[test]
fn generate_cava_config_includes_required_sections() {
    let zeros: [String; 8] = std::array::from_fn(|_| "#000000".into());
    let cfg = cfg_for(&zeros, &zeros, CavaView::default(), 80);
    assert!(cfg.contains("[general]"), "missing [general]:\n{}", cfg);
    assert!(cfg.contains("[input]"), "missing [input]:\n{}", cfg);
    assert!(cfg.contains("[output]"), "missing [output]:\n{}", cfg);
    assert!(cfg.contains("[color]"), "missing [color]:\n{}", cfg);
}

#[test]
fn default_view_keeps_the_original_config_values() {
    let cfg = plain_cfg(CavaView::default(), 80);
    for line in [
        "bars = 0",
        "bar_width = 1",
        "bar_spacing = 0",
        "lower_cutoff_freq = 10",
        "higher_cutoff_freq = 18000",
    ] {
        assert!(cfg.lines().any(|l| l == line), "missing {line}:\n{cfg}");
    }
}

#[test]
fn fixed_band_count_sets_bars_and_widens_bars_to_fill_the_width() {
    let view = CavaView {
        bands: 32,
        ..CavaView::default()
    };
    let cfg = plain_cfg(view, 80);
    assert!(cfg.lines().any(|l| l == "bars = 32"), "{cfg}");
    assert!(cfg.lines().any(|l| l == "bar_width = 2"), "{cfg}");
}

#[test]
fn band_count_above_the_width_is_capped_to_one_band_per_column() {
    let view = CavaView {
        bands: 256,
        ..CavaView::default()
    };
    let cfg = plain_cfg(view, 60);
    assert!(cfg.lines().any(|l| l == "bars = 60"), "{cfg}");
    assert!(cfg.lines().any(|l| l == "bar_width = 1"), "{cfg}");
}

#[test]
fn frequency_range_reaches_the_cutoff_keys() {
    let view = CavaView {
        low_hz: 50,
        high_hz: 12000,
        ..CavaView::default()
    };
    let cfg = plain_cfg(view, 80);
    assert!(cfg.lines().any(|l| l == "lower_cutoff_freq = 50"), "{cfg}");
    assert!(
        cfg.lines().any(|l| l == "higher_cutoff_freq = 12000"),
        "{cfg}"
    );
}

fn cava_available() -> bool {
    std::process::Command::new("cava")
        .arg("-v")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok()
}

#[tokio::test]
#[serial]
async fn stop_cava_on_unspawned_app_is_noop() {
    let tempdir = common::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let mut config = Config::new();
    config.daemon = false;
    let mut app = App::new(config);
    let _ = key(KeyCode::Esc);
    app.stop_cava();
}

#[tokio::test]
#[serial]
async fn start_cava_with_real_binary_then_stop() {
    if !cava_available() {
        eprintln!("skipping: cava binary not available");
        return;
    }
    let tempdir = common::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let mut config = Config::new();
    config.daemon = false;
    let mut app = App::new(config);
    let g: [String; 8] = std::array::from_fn(|_| "#ff00ff".into());
    let h: [String; 8] = std::array::from_fn(|_| "#00ff00".into());
    app.start_cava(&g, &h, 40, CavaView::default());
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    app.stop_cava();
}
