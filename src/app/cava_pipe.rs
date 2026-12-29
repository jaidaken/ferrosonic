//! cava subprocess: spawn, drain, config generation.

use std::os::unix::io::FromRawFd;
use std::time::{Duration, Instant};

use tracing::{error, info};

use super::{App, CavaColor, CavaRow, CavaSpan, SettingsState};
use crate::cava_user::CavaUserConfig;
use crate::cava_view::{BandLayout, CavaColors, CavaOption, CavaPlan, CavaView};
use crate::ui::theme::ThemeData;

/// A cava that dies this soon after its start refused its config.
const CAVA_STARTUP: Duration = Duration::from_secs(5);
/// Presses closer together than this cause one restart, after the last of them.
const CAVA_SETTLE: Duration = Duration::from_millis(150);
/// A cava that refuses its config prints why and exits within this time.
const CAVA_REFUSAL: Duration = Duration::from_millis(100);
/// Show a new cava after this time even if its bars are still empty.
const CAVA_FIRST_BARS: Duration = Duration::from_millis(1500);
/// Longest cava error text put in a notification.
const CAVA_ERROR_CHARS: usize = 160;

/// One cava process with the pty it draws on. Dropping it ends the process.
pub(super) struct CavaRun {
    process: std::process::Child,
    master: std::fs::File,
    parser: vt100::Parser,
    started: Instant,
    /// Removes the generated config file on drop.
    _config: tempfile::NamedTempFile,
}

impl Drop for CavaRun {
    fn drop(&mut self) {
        // Both fail only when the process is gone already.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl CavaRun {
    fn drain(&mut self) -> DrainOutcome {
        drain_into_parser(&mut self.master, &mut self.parser)
    }

    /// Whether this cava accepted its config and has bars to show.
    fn has_drawn(&self) -> bool {
        let age = self.started.elapsed();
        age >= CAVA_FIRST_BARS
            || (age >= CAVA_REFUSAL && !self.parser.screen().contents().trim().is_empty())
    }
}

impl App {
    /// Spawn cava on a pty sized to the terminal. A running cava stays on
    /// screen until the new one has drawn its first bars.
    pub fn start_cava(&mut self, settings: &SettingsState) {
        self.cava_next = None;
        self.cava_due = None;

        // Backstop: remove cava configs leaked by a SIGKILLed prior session.
        crate::io_util::sweep_stale_tmp_files("ferrosonic-cava-", ".conf", Duration::from_hours(1));

        let (term_w, term_h) = crossterm::terminal::size().unwrap_or((80, 24));
        let view = &settings.cava_view;
        let plan = settings.cava_plan();
        let axis_rows = u16::from(view.axes);
        let cava_h =
            crate::num::u16_sat((u32::from(term_h) * u32::from(settings.cava_size) / 100).max(4))
                .saturating_sub(axis_rows);
        let layout = plan.layout(view.plot_width(term_w), cava_h);
        let cava_w = layout.cols.max(1);

        let mut master: libc::c_int = 0;
        let mut slave: libc::c_int = 0;
        unsafe {
            if libc::openpty(
                &raw mut master,
                &raw mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) != 0
            {
                error!("openpty failed");
                return;
            }

            let ws = libc::winsize {
                ws_row: cava_h,
                ws_col: cava_w,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            libc::ioctl(slave, libc::TIOCSWINSZ, &ws);
        }

        // Dup before from_raw_fd takes ownership.
        let slave_stdin_fd = unsafe { libc::dup(slave) };
        let slave_stderr_fd = unsafe { libc::dup(slave) };
        let slave_stdout = unsafe { std::fs::File::from_raw_fd(slave) };
        let slave_stdin = unsafe { std::fs::File::from_raw_fd(slave_stdin_fd) };
        let slave_stderr = unsafe { std::fs::File::from_raw_fd(slave_stderr_fd) };
        let cfg_body = generate_cava_config(
            settings.current_theme(),
            view,
            &settings.cava_user,
            &plan,
            layout,
        );
        let cfg = match write_cava_config(&cfg_body) {
            Ok(f) => f,
            Err(e) => {
                error!("Failed to write cava config: {}", e);
                unsafe {
                    libc::close(master);
                }
                return;
            }
        };
        let config_path = cfg.path().to_path_buf();
        let mut cmd = std::process::Command::new("cava");
        cmd.arg("-p").arg(&config_path);
        cmd.stdout(std::process::Stdio::from(slave_stdout))
            .stderr(std::process::Stdio::from(slave_stderr))
            .stdin(std::process::Stdio::from(slave_stdin))
            .env("TERM", "xterm-256color");

        crate::proc_util::set_die_with_parent(&mut cmd);
        match cmd.spawn() {
            Ok(child) => {
                unsafe {
                    let flags = libc::fcntl(master, libc::F_GETFL);
                    libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }

                let master_file = unsafe { std::fs::File::from_raw_fd(master) };
                let parser = vt100::Parser::new(cava_h, cava_w, 0);

                self.cava_next = Some(CavaRun {
                    process: child,
                    master: master_file,
                    parser,
                    started: Instant::now(),
                    _config: cfg,
                });
                info!("Cava started in noncurses mode ({}x{})", cava_w, cava_h);
            }
            Err(e) => {
                error!("Failed to start cava: {}", e);
                unsafe {
                    libc::close(master);
                }
            }
        }
    }

    /// The user's cava config as it is on disk now; empty while cava refuses that text.
    pub(super) fn load_cava_user(&self) -> CavaUserConfig {
        let user = CavaUserConfig::load();
        if self.cava_refused.as_deref() == Some(user.text()) {
            CavaUserConfig::default()
        } else {
            user
        }
    }

    /// Load the user's cava config, and start cava when the visualiser is on.
    pub(super) async fn launch_cava(&mut self) {
        let user = self.load_cava_user();
        let wanted = {
            let mut cs = self.client_state.write().await;
            // Settings shows these values even while the visualiser is off.
            cs.settings_state.cava_user = user;
            cs.cava_available && cs.settings_state.cava_enabled.is_on()
        };
        if wanted {
            self.restart_cava().await;
        }
    }

    /// Whether a cava runs or is about to.
    pub(super) const fn cava_active(&self) -> bool {
        self.cava.is_some() || self.cava_next.is_some() || self.cava_due.is_some()
    }

    /// Restart cava with the new settings or size once no more changes arrive.
    pub(super) fn restart_cava_soon(&mut self) {
        self.cava_due = Some(Instant::now() + CAVA_SETTLE);
    }

    /// Re-read the user's cava config, then start cava with the current settings.
    pub(super) async fn restart_cava(&mut self) {
        let user = self.load_cava_user();
        let settings = {
            let mut cs = self.client_state.write().await;
            cs.settings_state.cava_user = user;
            cs.settings_state.clone()
        };
        self.start_cava(&settings);
    }

    /// Report why cava refused to start; retry once without the user's config.
    async fn recover_cava(&mut self, why: &str) {
        self.stop_cava();
        let user = {
            let mut cs = self.client_state.write().await;
            cs.cava_screen.clear();
            std::mem::take(&mut cs.settings_state.cava_user)
        };
        error!("cava exited at start: {why}");
        let message = if user.is_empty() {
            format!("Cava exited: {why}")
        } else {
            format!("Your cava config was ignored: {why}")
        };
        self.client_state.write().await.notify_error(message);
        if user.is_empty() {
            // cava fails without the user's config too, so that config is not to blame.
            self.cava_refused = None;
        } else {
            self.cava_refused = Some(user.text().to_string());
            self.restart_cava().await;
        }
    }

    /// End every cava process and cancel a planned restart.
    pub fn stop_cava(&mut self) {
        self.cava = None;
        self.cava_next = None;
        self.cava_due = None;
    }

    /// Drains cava pty into `client_state.cava_screen` for local render.
    pub(super) async fn read_cava_output(&mut self) {
        if self.cava_due.is_some_and(|at| at <= Instant::now()) {
            self.restart_cava().await;
        }
        let mut fresh = false;
        if let Some(next) = &mut self.cava_next {
            if matches!(next.drain(), DrainOutcome::Eof | DrainOutcome::HardError) {
                let why = cava_error_text(next.parser.screen());
                self.recover_cava(&why).await;
                return;
            }
            if next.has_drawn() {
                self.cava = self.cava_next.take();
                fresh = true;
            }
        }

        let Some(run) = &mut self.cava else { return };
        match run.drain() {
            DrainOutcome::NoData if !fresh => {}
            DrainOutcome::Bytes | DrainOutcome::NoData => {
                let cava_screen = screen_to_cava_rows(run.parser.screen());
                self.client_state.write().await.cava_screen = cava_screen;
            }
            // The next cava takes over from this one, or reports its own failure.
            DrainOutcome::Eof | DrainOutcome::HardError if self.cava_next.is_some() => {
                self.cava = None;
            }
            DrainOutcome::Eof | DrainOutcome::HardError => {
                let why = cava_error_text(run.parser.screen());
                if run.started.elapsed() < CAVA_STARTUP {
                    self.recover_cava(&why).await;
                } else {
                    self.stop_cava();
                    let mut cs = self.client_state.write().await;
                    cs.cava_screen.clear();
                    cs.notify_error("Cava stopped");
                }
            }
        }
    }
}

fn write_cava_config(body: &str) -> std::io::Result<tempfile::NamedTempFile> {
    use std::io::Write as _;
    let mut f = tempfile::Builder::new()
        .prefix("ferrosonic-cava-")
        .suffix(".conf")
        .tempfile()?;
    f.write_all(body.as_bytes())?;
    Ok(f)
}

/// What cava printed before it exited, on one bounded line.
fn cava_error_text(screen: &vt100::Screen) -> String {
    let text = screen.contents();
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return "no message".to_string();
    }
    words.join(" ").chars().take(CAVA_ERROR_CHARS).collect()
}

/// Result of one non-blocking drain of the cava pty.
#[derive(Debug, PartialEq, Eq)]
pub enum DrainOutcome {
    /// Fresh bytes were parsed; the screen changed.
    Bytes,
    /// Nothing available; normal between frames.
    NoData,
    /// Slave end closed; the cava subprocess has exited.
    Eof,
    /// Unrecoverable read error; caller resets cava state.
    HardError,
}

/// Drain `reader` into `parser`. Caller resets state on `Eof` or
/// `HardError`; `NoData` (`WouldBlock`) is normal between frames.
pub fn drain_into_parser<R: std::io::Read>(
    reader: &mut R,
    parser: &mut vt100::Parser,
) -> DrainOutcome {
    let mut buf = [0u8; 16384];
    let mut got_data = false;
    let mut saw_eof = false;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                saw_eof = true;
                break;
            }
            Ok(n) => {
                parser.process(&buf[..n]);
                got_data = true;
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(_) => return DrainOutcome::HardError,
        }
    }
    if got_data {
        DrainOutcome::Bytes
    } else if saw_eof {
        DrainOutcome::Eof
    } else {
        DrainOutcome::NoData
    }
}

/// Pure logic: vt100 screen to `CavaRow` vec. Tests feed bytes into a
/// `vt100::Parser` then call this directly.
#[must_use]
pub fn screen_to_cava_rows(screen: &vt100::Screen) -> Vec<CavaRow> {
    let (rows, cols) = screen.size();
    let mut cava_screen = Vec::with_capacity(rows as usize);

    for row in 0..rows {
        let mut spans: Vec<CavaSpan> = Vec::new();
        let mut cur_text = String::new();
        let mut run_colors = (CavaColor::Default, CavaColor::Default);

        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            let colors = (
                vt100_color_to_cava(cell.fgcolor()),
                vt100_color_to_cava(cell.bgcolor()),
            );

            if colors != run_colors {
                if !cur_text.is_empty() {
                    let (fg, bg) = run_colors;
                    let text = std::mem::take(&mut cur_text);
                    spans.push(CavaSpan { text, fg, bg });
                }
                run_colors = colors;
            }

            let contents = cell.contents();
            if contents.is_empty() {
                cur_text.push(' ');
            } else {
                cur_text.push_str(&contents);
            }
        }
        if !cur_text.is_empty() {
            let (fg, bg) = run_colors;
            let text = cur_text;
            spans.push(CavaSpan { text, fg, bg });
        }
        cava_screen.push(CavaRow { spans });
    }
    cava_screen
}

const fn vt100_color_to_cava(color: vt100::Color) -> CavaColor {
    match color {
        vt100::Color::Default => CavaColor::Default,
        vt100::Color::Idx(i) => CavaColor::Indexed(i),
        vt100::Color::Rgb(r, g, b) => CavaColor::Rgb(r, g, b),
    }
}

/// Values ferrosonic wants when the user's cava config does not set them.
const BASE_CONFIG: &str = "\
[general]
framerate = 60
autosens = 1
overshoot = 0

[smoothing]
monstercat = 0
waves = 0
noise_reduction = 11
";

/// Capture format for the default input; a method the user picked keeps cava's own.
const BASE_INPUT: &str = "
[input]
sample_rate = 96000
sample_bits = 32
remix = 1
";

/// Build cava's config in three layers: ferrosonic defaults, the user's cava
/// config, then overrides. cava keeps the last value of a repeated key.
#[must_use]
pub fn generate_cava_config(
    theme: &ThemeData,
    view: &CavaView,
    user: &CavaUserConfig,
    plan: &CavaPlan,
    layout: BandLayout,
) -> String {
    let mut parts = vec![BASE_CONFIG.to_string()];
    if user.default_input() {
        parts.push(BASE_INPUT.to_string());
    }
    parts.push(user.text().to_string());
    parts.push(output_config(plan, layout));
    for opt in [
        CavaOption::Framerate,
        CavaOption::Autosens,
        CavaOption::Sensitivity,
        CavaOption::NoiseReduction,
        CavaOption::Monstercat,
        CavaOption::Waves,
    ] {
        if view.get(opt).is_some() {
            if let Some((section, key)) = opt.ini_key().split_once(':') {
                parts.push(format!("[{section}]\n{key} = {}", plan.get(opt)));
            }
        }
    }
    let use_theme = match view.colors {
        CavaColors::Auto => !user.has_colors(),
        CavaColors::Theme => true,
        CavaColors::Cava => false,
    };
    if use_theme {
        parts.push(theme_config(theme));
    }
    // The blank line ends a user file whose last line is a "\\" continuation.
    parts.join("\n\n") + "\n"
}

/// The part ferrosonic must own: the output it can capture, and bars that fit the pane.
fn output_config(plan: &CavaPlan, layout: BandLayout) -> String {
    let stereo = plan.get(CavaOption::Stereo) != 0;
    // cava rejects a fixed count below one bar per channel.
    let auto = plan.get(CavaOption::Bands) == 0 || (stereo && layout.bands < 2);
    let mut lines = vec![
        "[general]".to_string(),
        format!("bars = {}", if auto { 0 } else { layout.bands }),
        format!("bar_width = {}", layout.bar_width),
        format!("bar_spacing = {}", layout.bar_spacing),
        format!("lower_cutoff_freq = {}", plan.get(CavaOption::LowFreq)),
        format!("higher_cutoff_freq = {}", plan.get(CavaOption::HighFreq)),
    ];
    if plan.axes {
        lines.push("max_height = 100".to_string());
    }
    lines.extend([
        "[output]".to_string(),
        "method = noncurses".to_string(),
        format!("orientation = {}", plan.orientation().ini_value()),
        format!("channels = {}", if stereo { "stereo" } else { "mono" }),
        format!("reverse = {}", plan.get(CavaOption::Reverse)),
        "xaxis = none".to_string(),
        "synchronized_sync = 1".to_string(),
        "disable_blanking = 1".to_string(),
    ]);
    if !stereo {
        // cava exits on split_stereo with mono output.
        lines.push("split_stereo = 0".to_string());
    }
    if plan.axes {
        lines.push("waveform = 0".to_string());
    }
    lines.join("\n")
}

fn theme_config(theme: &ThemeData) -> String {
    let mut lines = vec![
        "[color]\ntheme = none\nbackground = default\nforeground = default\nblend_direction = up"
            .to_string(),
    ];
    for (name, stops) in [
        ("gradient", &theme.cava_gradient),
        ("horizontal_gradient", &theme.cava_horizontal_gradient),
    ] {
        lines.push(format!("{name} = 1"));
        for (i, color) in stops.iter().enumerate() {
            lines.push(format!("{name}_color_{} = '{color}'", i + 1));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(rows: u16, cols: u16, input: &[u8]) -> Vec<CavaRow> {
        let mut parser = vt100::Parser::new(rows, cols, 0);
        parser.process(input);
        screen_to_cava_rows(parser.screen())
    }

    #[test]
    fn empty_input_yields_empty_rows() {
        let rows = parse(2, 4, b"");
        assert_eq!(rows.len(), 2);
        for row in &rows {
            assert!(row.spans.iter().all(|s| s.text.chars().all(|c| c == ' ')));
        }
    }

    #[test]
    fn ascii_text_renders_into_a_single_span() {
        let rows = parse(1, 8, b"hello");
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        let text: String = row.spans.iter().map(|s| s.text.as_str()).collect();
        assert!(text.starts_with("hello"));
    }

    #[test]
    fn fg_color_change_produces_multiple_spans() {
        let mut input = Vec::new();
        input.extend_from_slice(b"\x1b[31mAA");
        input.extend_from_slice(b"\x1b[32mBB");
        let rows = parse(1, 4, &input);
        let row = &rows[0];
        let colors: Vec<CavaColor> = row.spans.iter().map(|s| s.fg).collect();
        assert!(
            colors.windows(2).any(|w| w[0] != w[1]),
            "expected at least one color change across spans; got {colors:?}"
        );
    }

    #[test]
    fn rgb_color_round_trips() {
        let input = b"\x1b[38;2;255;128;64mX";
        let rows = parse(1, 1, input);
        let row = &rows[0];
        assert!(
            row.spans
                .iter()
                .any(|s| matches!(s.fg, CavaColor::Rgb(255, 128, 64))),
            "expected RGB(255,128,64) span; got {:?}",
            row.spans.iter().map(|s| s.fg).collect::<Vec<_>>()
        );
    }

    #[test]
    fn indexed_color_is_preserved() {
        let input = b"\x1b[38;5;201mZ";
        let rows = parse(1, 1, input);
        let row = &rows[0];
        assert!(
            row.spans
                .iter()
                .any(|s| matches!(s.fg, CavaColor::Indexed(201))),
            "expected Indexed(201) span"
        );
    }

    #[test]
    fn rows_match_screen_dimensions() {
        let rows = parse(5, 10, b"hi");
        assert_eq!(rows.len(), 5);
    }
}
