//! cava config generation + lifecycle tests.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ferrosonic::app::cava_pipe::generate_cava_config;
use ferrosonic::app::App;
use ferrosonic::cava_user::CavaUserConfig;
use ferrosonic::cava_view::{CavaColors, CavaOption, CavaView};
use ferrosonic::config::Config;
use ferrosonic::config::Switch;
use ferrosonic::ui::theme::ThemeData;
use serial_test::serial;

fn themed(g: &str, h: &str) -> ThemeData {
    ThemeData {
        cava_gradient: std::array::from_fn(|i| format!("{g}{i:02x}")),
        cava_horizontal_gradient: std::array::from_fn(|i| format!("{h}{i:02x}")),
        ..ThemeData::default_theme()
    }
}

/// The value cava ends up with for each `section:key`: it keeps the last one.
fn effective(view: CavaView, user: &str, plot_w: u16) -> CavaUserConfig {
    let user = CavaUserConfig::parse(user);
    let plan = view.resolve(&user);
    CavaUserConfig::parse(&generate_cava_config(
        &themed("#aabb", "#1122"),
        &view,
        &user,
        &plan,
        plan.layout(plot_w, 20),
    ))
}

fn assert_keys(cfg: &CavaUserConfig, want: &[(&str, &str)]) {
    for (key, value) in want {
        assert_eq!(cfg.get(key), Some(*value), "{key}\n{}", cfg.text());
    }
}

fn key(code: KeyCode) -> KeyEvent {
    let mut k = KeyEvent::new(code, KeyModifiers::NONE);
    k.kind = KeyEventKind::Press;
    k
}

#[test]
fn without_a_cava_config_the_ferrosonic_defaults_apply() {
    let cfg = effective(CavaView::default(), "", 80);
    assert_keys(
        &cfg,
        &[
            ("general:bars", "0"),
            ("general:bar_width", "1"),
            ("general:bar_spacing", "0"),
            ("general:lower_cutoff_freq", "10"),
            ("general:higher_cutoff_freq", "18000"),
            ("general:framerate", "60"),
            ("input:sample_rate", "96000"),
            ("output:method", "noncurses"),
            ("output:orientation", "horizontal"),
            ("output:channels", "mono"),
            ("smoothing:noise_reduction", "11"),
            ("color:gradient_color_1", "#aabb00"),
            ("color:gradient_color_8", "#aabb07"),
            ("color:horizontal_gradient_color_8", "#112207"),
        ],
    );
}

const USER: &str = "[general]\nframerate = 30\nbar_width = 3\nbar_spacing = 1\nhigher_cutoff_freq = 9000\n\
[input]\nmethod = fifo\nsource = /tmp/x\n[output]\nmethod = raw\nchannels = stereo\norientation = top\n\
[color]\ntheme = 'mine'\n[smoothing]\nmonstercat = 1.5\n[eq]\n1 = 2\n";

#[test]
fn the_users_cava_config_wins_over_the_defaults() {
    let cfg = effective(CavaView::default(), USER, 81);
    assert_keys(
        &cfg,
        &[
            ("general:framerate", "30"),
            ("general:bar_width", "3"),
            ("general:bar_spacing", "1"),
            ("general:higher_cutoff_freq", "9000"),
            ("input:source", "/tmp/x"),
            ("output:method", "noncurses"),
            ("output:channels", "stereo"),
            ("output:orientation", "top"),
            ("color:theme", "mine"),
            ("smoothing:monstercat", "1.5"),
            ("eq:1", "2"),
        ],
    );
    assert_eq!(cfg.get("color:gradient"), None, "cava's colors stay");
    assert_eq!(
        cfg.get("input:sample_rate"),
        None,
        "their input, their rate"
    );
}

#[test]
fn an_override_changes_only_its_own_option() {
    let view = CavaView {
        framerate: Some(120),
        colors: CavaColors::Theme,
        ..CavaView::default()
    };
    let cfg = effective(view, USER, 81);
    assert_keys(
        &cfg,
        &[
            ("general:framerate", "120"),
            ("general:higher_cutoff_freq", "9000"),
            ("output:channels", "stereo"),
            ("smoothing:monstercat", "1.5"),
            ("color:theme", "none"),
            ("color:gradient_color_1", "#aabb00"),
        ],
    );
}

#[test]
fn values_cava_would_refuse_are_corrected() {
    let view = CavaView {
        high_hz: Some(24000),
        ..CavaView::default()
    };
    let user = "[general]\nlower_cutoff_freq = 30000\n[input]\nmethod = fifo\n[output]\nsplit_stereo = 1\nchannels = mono\n";
    assert_keys(
        &effective(view, user, 80),
        &[
            ("general:higher_cutoff_freq", "22050"),
            ("general:lower_cutoff_freq", "10"),
            ("output:split_stereo", "0"),
        ],
    );
}

#[test]
fn axes_force_mono_bars_from_the_bottom() {
    let view = CavaView {
        axes: true,
        stereo: Some(true),
        ..CavaView::default()
    };
    assert_keys(
        &effective(view, USER, 80),
        &[
            ("output:orientation", "bottom"),
            ("output:channels", "mono"),
            ("output:reverse", "0"),
        ],
    );
}

#[test]
fn bars_always_fit_the_pane() {
    for user in [
        "",
        USER,
        "[general]\nbars = 300\nbar_width = 5\nbar_spacing = 9\n",
    ] {
        let user = CavaUserConfig::parse(user);
        for opt in 0..=5 {
            for stereo in [false, true] {
                for bands in [None, Some(0), Some(8), Some(256)] {
                    let mut view = CavaView {
                        bands,
                        stereo: Some(stereo),
                        ..CavaView::default()
                    };
                    view.set(CavaOption::Orientation, Some(opt));
                    let plan = view.resolve(&user);
                    for (w, h) in [(1, 1), (7, 4), (80, 20), (1300, 60)] {
                        let l = plan.layout(w, h);
                        let len = if matches!(opt, 2 | 3 | 5) { h } else { w };
                        let used = l.bands * l.bar_width + (l.bands - 1) * l.bar_spacing;
                        assert!(l.bands >= 1 && used <= len, "{l:?} in {w}x{h}");
                        assert!(
                            !stereo || l.bands == 1 || l.bands.is_multiple_of(2),
                            "{l:?}"
                        );
                    }
                }
            }
        }
    }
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
    let tempdir = testkit::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let mut config = Config::new();
    config.daemon = Switch::Off;
    let mut app = App::new(&config);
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
    let tempdir = testkit::tempdir();
    std::env::set_var("FERROSONIC_CONFIG_DIR", tempdir.path());
    let mut config = Config::new();
    config.daemon = Switch::Off;
    let mut app = App::new(&config);
    let settings = app.client_state.read().await.settings_state.clone();
    app.start_cava(&settings);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    app.stop_cava();
}
