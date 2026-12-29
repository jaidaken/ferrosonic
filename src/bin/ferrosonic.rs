use std::fs::{self, OpenOptions};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use futures::FutureExt;
use tracing::info;
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

use ferrosonic::app::spawn_daemon::spawn_and_wait;
use ferrosonic::app::App;
use ferrosonic::config::paths::{chosen_config_file, config_dir, config_file, set_config_file};
use ferrosonic::config::Config;
use ferrosonic::error::ConfigError;
use ferrosonic::ipc::path::socket_path;
use ferrosonic::ipc::{DaemonClient, DaemonRequest, DaemonResponse, SocketClient};

const DAEMON_SPAWN_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Parser, Debug)]
#[command(name = "ferrosonic")]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Use this config file, for reads and saves, instead of the default one.
    #[arg(short, long, value_name = "FILE")]
    config: Option<PathBuf>,

    #[arg(short, long)]
    verbose: bool,

    /// Skip the daemon auto-spawn / connect; run in-process.
    #[arg(long)]
    standalone: bool,

    /// Internal: run as the background daemon. The TUI re-execs itself with
    /// this; not for direct use.
    #[arg(long, hide = true)]
    daemon: bool,
}

/// Returned guard must outlive the program; dropping it ends the
/// non-blocking writer task. The daemon mode logs to a separate file.
fn init_logging(
    verbose: bool,
    daemon: bool,
) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let log_dir = config_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
    if let Err(e) = fs::create_dir_all(&log_dir) {
        eprintln!("Warning: Could not create log directory: {}", e);
        return None;
    }
    let log_name = if daemon {
        "ferrosonicd.log"
    } else {
        "ferrosonic.log"
    };
    let log_file = log_dir.join(log_name);
    let file = match OpenOptions::new().create(true).append(true).open(&log_file) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Warning: Could not open log file: {}", e);
            return None;
        }
    };
    let (non_blocking, guard) = tracing_appender::non_blocking(file);
    let filter = if verbose {
        EnvFilter::new("ferrosonic=debug")
    } else {
        EnvFilter::new("ferrosonic=info")
    };
    let registry = tracing_subscriber::registry().with(filter).with(
        fmt::layer()
            .with_writer(non_blocking)
            .with_ansi(false)
            .with_target(false),
    );
    registry.init();
    if verbose {
        eprintln!("Logging to: {}", log_file.display());
    }
    Some(guard)
}

/// Restore the terminal on panic so the user isn't left in raw mode
/// after a crash.
fn install_tui_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = crossterm::terminal::disable_raw_mode();
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::terminal::LeaveAlternateScreen,
            crossterm::event::DisableMouseCapture,
            crossterm::cursor::Show,
        );
        tracing::error!("Panic: {}", info);
        prev(info);
    }));
}

fn install_daemon_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("Panic: {}", info);
        prev(info);
    }));
}

fn load_config(path: Option<&std::path::Path>) -> anyhow::Result<Config> {
    if let Some(path) = path {
        info!("Loading config from {}", path.display());
        set_config_file(path).with_context(|| format!("cannot open {}", path.display()))?;
    } else {
        info!("Loading default config");
    }
    match Config::load_default() {
        Ok(config) => Ok(config),
        Err(ConfigError::NotFound { path }) => {
            info!("No config found at {}, using defaults", path);
            Ok(Config::new())
        }
        // Defaults here would look like a lost setup, so stop and name the fault.
        Err(e) => {
            tracing::error!("Config not loaded: {}", e);
            let path = config_file().unwrap_or_default();
            Err(e).with_context(|| format!("cannot use the config file {}", path.display()))
        }
    }
}

/// Fail when the daemon that already runs uses another file than `chosen`.
async fn check_daemon_config(
    client: &SocketClient,
    chosen: &std::path::Path,
) -> anyhow::Result<()> {
    let DaemonResponse::Snapshot(state) = client.request(DaemonRequest::Snapshot).await? else {
        anyhow::bail!("unexpected reply from the daemon");
    };
    let used = state
        .config_path
        .map(|p| p.canonicalize().unwrap_or(p))
        .context("the daemon that runs now is too old for --config; stop it first")?;
    anyhow::ensure!(
        used == chosen,
        "a daemon already runs with {}; stop it first, or add --standalone",
        used.display()
    );
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let _log_guard = init_logging(args.verbose, args.daemon);

    let config = load_config(args.config.as_deref())?;

    // Internal daemon mode: the TUI re-execs the binary with --daemon.
    if args.daemon {
        install_daemon_panic_hook();
        return ferrosonic::daemon::run(config).await;
    }

    install_tui_panic_hook();
    info!("Ferrosonic starting...");

    info!(
        "Server: {}",
        if config.base_url.is_empty() {
            "(not configured)"
        } else {
            &config.base_url
        }
    );

    let mut app = if args.standalone {
        info!("--standalone: forcing in-process mode");
        App::new(&config)
    } else if !config.daemon.is_on() {
        info!("Daemon mode disabled in config; running in-process");
        App::new(&config)
    } else {
        let path = socket_path();
        if let Some(client) = connect_or_spawn(&path).await {
            info!("Connected to the daemon at {}", path.display());
            if let Some(chosen) = chosen_config_file() {
                check_daemon_config(&client, &chosen).await?;
            }
            App::with_remote_client(client, config)
        } else {
            let daemon_log = config_dir()
                .unwrap_or_else(|| PathBuf::from("/tmp"))
                .join("ferrosonicd.log");
            eprintln!("ferrosonic: could not reach the background daemon.");
            eprintln!();
            eprintln!("  Socket path : {}", path.display());
            eprintln!("  Daemon log  : {}", daemon_log.display());
            eprintln!();
            eprintln!("Try one of:");
            eprintln!("  - Inspect the daemon log for spawn errors.");
            eprintln!("  - Remove a stale socket: rm {}", path.display());
            eprintln!("  - Run with --standalone to skip the daemon this session.");
            eprintln!("  - Set Daemon=false in your config to disable persistent playback.");
            anyhow::bail!("daemon unreachable; see message above");
        }
    };

    // A panic must still reach process::exit below: unwinding out of main drops the
    // runtime, which waits for the input thread, and that thread spins on a closed terminal.
    let failed = match std::panic::AssertUnwindSafe(app.run()).catch_unwind().await {
        Ok(Ok(())) => false,
        Ok(Err(e)) => {
            tracing::error!("Application error: {}", e);
            true
        }
        // The panic hook already logged it and restored the terminal.
        Err(_) => true,
    };
    info!("Ferrosonic exiting...");

    // Force-exit: a stuck blocking task in the dropping runtime can otherwise
    // hang the process after quit (terminal already restored by run()).
    drop(_log_guard);
    std::process::exit(i32::from(failed));
}

async fn connect_or_spawn(path: &std::path::Path) -> Option<std::sync::Arc<SocketClient>> {
    if let Ok(client) = SocketClient::connect(path).await {
        return Some(client);
    }
    match spawn_and_wait(path, DAEMON_SPAWN_TIMEOUT).await {
        Ok(()) => SocketClient::connect(path).await.ok(),
        Err(_) => None,
    }
}
