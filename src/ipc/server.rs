//! Daemon-side IPC server: one task per connected client. `L60_FILE` exempt (temp): prompt 4 IPC hardening sprint will rewrite + add coverage.

use std::path::Path;
use std::sync::Arc;

use tokio::io::AsyncWriteExt;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;
use tracing::{debug, error, info, warn};

use crate::daemon::DaemonCore;
use crate::ipc::client::InProcessClient;
use crate::ipc::frame::{
    read_frame_lenient_with_cap, write_frame, Frame, FrameError, FrameRead, MAX_REQUEST_FRAME_BYTES,
};
use crate::ipc::path::ensure_parent_dir;
use crate::ipc::protocol::{DaemonEvent, DaemonRequest, DaemonResponse};
use crate::ipc::DaemonClient;

const EVENT_FORWARD_CAPACITY: usize = 256;
/// Close a connection that sends no frame for this long. Clients send a
/// `Ping` every `PING_INTERVAL` (`socket_client.rs`, 5s), so only a dead or wedged client trips it.
const IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);

/// Reserve two slots so the snapshot pair is sent atomically or not at all; partial sends would leave the client desynced.
async fn try_send_resync(tx: &tokio::sync::mpsc::Sender<Frame>, core: &Arc<DaemonCore>) -> bool {
    let Ok(p1) = tx.try_reserve() else {
        return false;
    };
    let Ok(p2) = tx.try_reserve() else {
        drop(p1);
        return false;
    };
    let snap = core.snapshot().await;
    p1.send(Frame::Event(DaemonEvent::NowPlayingChanged(Box::new(
        snap.now_playing.clone(),
    ))));
    p2.send(Frame::Event(DaemonEvent::QueueChanged {
        queue: snap.queue.clone(),
        position: snap.queue_position,
    }));
    true
}

/// Mask password/secret values via `serde_json` round-trip; on parse failure returns a placeholder so a malformed body containing a password is never logged raw.
fn redact_secrets_in_body(body: &str) -> String {
    let mut val: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return "<unparseable; redacted>".to_string(),
    };
    redact_in_value(&mut val);
    serde_json::to_string(&val).unwrap_or_else(|_| "<reserialize-failed; redacted>".to_string())
}

fn redact_in_value(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(map) => {
            for (k, vv) in map.iter_mut() {
                let lower = k.to_ascii_lowercase();
                if lower.contains("password") || lower.contains("secret") {
                    *vv = serde_json::Value::String("***".to_string());
                } else {
                    redact_in_value(vv);
                }
            }
        }
        serde_json::Value::Array(arr) => {
            for it in arr.iter_mut() {
                redact_in_value(it);
            }
        }
        _ => {}
    }
}

/// `Err` only on bind failure; per-connection errors are logged.
///
/// # Errors
/// Returns an `io::Error` if binding or serving the socket fails.
pub async fn serve(core: Arc<DaemonCore>, path: &Path) -> std::io::Result<()> {
    ensure_parent_dir(path)?;
    let _lock = acquire_socket_lock(path)?;
    handle_stale_socket(path).await?;

    let listener = UnixListener::bind(path)?;
    info!("ferrosonicd listening on {}", path.display());

    loop {
        tokio::select! {
            biased;
            () = core.shutdown_signal() => {
                info!("shutdown signalled; IPC accept loop exiting");
                return Ok(());
            }
            accepted = listener.accept() => match accepted {
                Ok((stream, _addr)) => {
                    let core = core.clone();
                    tokio::spawn(async move {
                        if let Err(e) = handle_connection(core, stream).await {
                            warn!("Client connection ended with error: {}", e);
                        }
                    });
                }
                Err(e) => {
                    error!("Accept failed: {}", e);
                    // Backoff: avoid spinning on EMFILE.
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    }
}

/// Holds lock for daemon lifetime so two daemons cannot race past `handle_stale_socket`.
fn acquire_socket_lock(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::io::AsRawFd;
    let lock_path = path.with_extension("lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)?;
    let r = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if r != 0 {
        let err = std::io::Error::last_os_error();
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            format!(
                "daemon already running (lock {} held: {})",
                lock_path.display(),
                err
            ),
        ));
    }
    Ok(file)
}

/// Connect-probe to detect a stale socket; flock above already serialised access.
async fn handle_stale_socket(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    if UnixStream::connect(path).await.is_ok() {
        Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            format!("daemon already running at {}", path.display()),
        ))
    } else {
        debug!("Removing stale socket at {}", path.display());
        std::fs::remove_file(path)?;
        Ok(())
    }
}

async fn answer(
    dispatcher: &dyn DaemonClient,
    tx: &tokio::sync::mpsc::Sender<Frame>,
    id: u64,
    req: DaemonRequest,
) {
    let payload = dispatcher.request(req).await.map_err(|e| e.to_string());
    if tx.send(Frame::Response { id, payload }).await.is_err() {
        debug!("Client left before the reply to request {}", id);
    }
}

// Cohesive single match/render; splitting would fragment one logical unit.
#[allow(clippy::too_many_lines)]
async fn handle_connection(core: Arc<DaemonCore>, stream: UnixStream) -> Result<(), FrameError> {
    // Counts toward active_clients for the connection's lifetime; the idle-exit
    // monitor only shuts down when this reaches 0.
    let _client = core.client_guard();
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = read_half;

    let dispatcher: Arc<dyn DaemonClient> = Arc::new(InProcessClient::new(core.clone()));
    let mut events: broadcast::Receiver<DaemonEvent> = dispatcher.subscribe();

    // mpsc serialises writes on the single write_half (UnixStream is !Sync).
    let (writer_tx, mut writer_rx) = tokio::sync::mpsc::channel::<Frame>(EVENT_FORWARD_CAPACITY);

    let writer_task = tokio::spawn(async move {
        while let Some(frame) = writer_rx.recv().await {
            if let Err(e) = write_frame(&mut write_half, &frame).await {
                debug!("Per-conn writer ending: {}", e);
                break;
            }
        }
        let _ = write_half.shutdown().await;
    });

    let event_writer_tx = writer_tx.clone();
    let event_core = core.clone();
    let event_task = tokio::spawn(async move {
        use tokio::sync::mpsc::error::TrySendError;
        let mut needs_resync = false;
        let mut last_resync_at: Option<std::time::Instant> = None;
        let mut retry = tokio::time::interval(std::time::Duration::from_millis(500));
        retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                ev_res = events.recv() => match ev_res {
                    Ok(ev) => match event_writer_tx.try_send(Frame::Event(ev)) {
                        Ok(()) => {
                            if needs_resync
                                && try_send_resync(&event_writer_tx, &event_core).await
                            {
                                needs_resync = false;
                                last_resync_at = Some(std::time::Instant::now());
                            }
                        }
                        Err(TrySendError::Full(_)) => {
                            needs_resync = true;
                        }
                        Err(TrySendError::Closed(_)) => break,
                    },
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        warn!("Event subscriber lagged by {}; will resync when room", n);
                        needs_resync = true;
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                _ = retry.tick() => {
                    if needs_resync {
                        let due = last_resync_at
                            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(500));
                        if due
                            && try_send_resync(&event_writer_tx, &event_core).await
                        {
                            needs_resync = false;
                            last_resync_at = Some(std::time::Instant::now());
                        }
                    }
                }
            }
        }
    });

    // One worker keeps a connection's requests in arrival order. The reader stays
    // free to answer Ping, so a client can tell a slow request from a hung daemon.
    let (req_tx, mut req_rx) =
        tokio::sync::mpsc::channel::<(u64, DaemonRequest)>(EVENT_FORWARD_CAPACITY);
    let worker_tx = writer_tx.clone();
    let worker_dispatcher = dispatcher.clone();
    let worker = tokio::spawn(async move {
        while let Some((id, req)) = req_rx.recv().await {
            answer(&*worker_dispatcher, &worker_tx, id, req).await;
        }
    });

    loop {
        let read = match tokio::time::timeout(
            IDLE_TIMEOUT,
            read_frame_lenient_with_cap(&mut reader, MAX_REQUEST_FRAME_BYTES),
        )
        .await
        {
            Err(_elapsed) => {
                warn!(
                    "Client idle for {:?} with no frame (missed keepalives); closing",
                    IDLE_TIMEOUT
                );
                break;
            }
            Ok(Ok(r)) => r,
            Ok(Err(FrameError::Closed)) => {
                debug!("Client closed connection");
                break;
            }
            Ok(Err(e)) => {
                warn!("Frame read error from client: {}", e);
                break;
            }
        };

        match read {
            FrameRead::Ok(Frame::Request {
                id,
                req: DaemonRequest::Ping,
            }) => {
                // A panic in a request ends the worker; close so the client sees it.
                if worker.is_finished() {
                    break;
                }
                let payload = Ok(DaemonResponse::Pong);
                let _ = writer_tx.send(Frame::Response { id, payload }).await;
            }
            // Beside the queue: the keychain can wait for the user, playback must not.
            FrameRead::Ok(Frame::Request {
                id,
                req: req @ DaemonRequest::UpdateServerConfig { .. },
            }) => {
                let (dispatcher, tx) = (dispatcher.clone(), writer_tx.clone());
                tokio::spawn(async move { answer(&*dispatcher, &tx, id, req).await });
            }
            FrameRead::Ok(Frame::Request { id, req }) => {
                if req_tx.send((id, req)).await.is_err() {
                    break;
                }
            }
            FrameRead::Ok(Frame::Response { id, .. }) => {
                warn!("Client sent a Response frame (id={}), ignoring", id);
            }
            FrameRead::Ok(Frame::Event(_)) => {
                warn!("Client sent an Event frame, ignoring");
            }
            FrameRead::UnknownRequest { id, body } => {
                // Bodies may carry password fields if an UpdateServerConfig
                // payload fails to deserialize for any reason; scrub
                // before logging.
                let redacted = redact_secrets_in_body(&body);
                warn!(
                    "Unknown request variant from client (id={}); replying with Err: {}",
                    id, redacted
                );
                let resp = Frame::Response {
                    id,
                    payload: Err(format!("unknown request variant: {redacted}")),
                };
                let _ = writer_tx.send(resp).await;
            }
            FrameRead::UnknownResponse { id, .. } => {
                warn!("Client sent a Response frame (id={}), ignoring", id);
            }
            FrameRead::UnknownEvent { .. } => {
                warn!("Client sent an Event frame, ignoring");
            }
        }
    }

    drop(req_tx);
    if let Err(e) = worker.await {
        error!("Request worker failed: {}", e);
    }
    // Drop last writer_tx so writer_task ends.
    drop(writer_tx);
    let _ = event_task.await;
    let _ = writer_task.await;
    Ok(())
}

#[cfg(test)]
mod redaction_tests {
    use super::redact_secrets_in_body;
    use serde_json::Value;

    fn redacted(body: &str) -> Value {
        serde_json::from_str(&redact_secrets_in_body(body)).expect("redacted output is valid json")
    }

    #[test]
    fn password_field_is_masked_and_plaintext_never_survives() {
        let out = redact_secrets_in_body(r#"{"password":"hunter2"}"#);
        assert!(
            !out.contains("hunter2"),
            "plaintext password must not survive: {out}"
        );
        assert_eq!(redacted(&out)["password"], Value::String("***".into()));
    }

    #[test]
    fn a_secret_named_field_is_masked() {
        assert_eq!(
            redacted(r#"{"api_secret":"xyz"}"#)["api_secret"],
            Value::String("***".into())
        );
    }

    #[test]
    fn a_password_key_without_the_word_secret_is_still_masked() {
        // The `contains("password") || contains("secret")` guard mutated to `&&`
        // would require both words, leaking a plain `password` field.
        assert_eq!(
            redacted(r#"{"password":"hunter2"}"#)["password"],
            Value::String("***".into())
        );
    }

    #[test]
    fn a_password_nested_in_an_object_is_masked() {
        let out = redact_secrets_in_body(r#"{"config":{"password":"hunter2"}}"#);
        assert!(
            !out.contains("hunter2"),
            "nested password must be redacted: {out}"
        );
        assert_eq!(
            redacted(&out)["config"]["password"],
            Value::String("***".into())
        );
    }

    #[test]
    fn a_password_inside_an_array_is_masked() {
        let out = redact_secrets_in_body(r#"{"items":[{"password":"hunter2"}]}"#);
        assert!(
            !out.contains("hunter2"),
            "array-nested password must be redacted: {out}"
        );
        assert_eq!(
            redacted(&out)["items"][0]["password"],
            Value::String("***".into())
        );
    }

    #[test]
    fn an_unparseable_body_is_fully_redacted() {
        assert_eq!(
            redact_secrets_in_body("not json {password: hunter2"),
            "<unparseable; redacted>"
        );
    }

    #[test]
    fn non_secret_fields_are_preserved() {
        let out = redacted(r#"{"username":"u","title":"song"}"#);
        assert_eq!(out["username"], Value::String("u".into()));
        assert_eq!(out["title"], Value::String("song".into()));
    }
}
