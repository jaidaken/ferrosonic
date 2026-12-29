//! `DaemonClient` over a Unix socket. Separate reader + writer tasks;
//! the reader demuxes Response (resolves pending) vs Event (broadcasts).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};
use tracing::{debug, error, warn};

use crate::ipc::frame::{read_frame_lenient, write_frame, Frame, FrameError, FrameRead};
use crate::ipc::protocol::{DaemonEvent, DaemonRequest, DaemonResponse, IpcError};
use crate::ipc::DaemonClient;

const EVENT_CHANNEL_CAPACITY: usize = 256;
const WRITER_QUEUE_DEPTH: usize = 256;
/// Keepalive cadence and the time allowed for each answer. The daemon closes a
/// connection idle for `IDLE_TIMEOUT` (`server.rs`); this stays well under it.
const PING_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);
/// Pings in a row without an answer before the daemon counts as hung.
const MISSED_PINGS: u32 = 2;
/// Bound for one request while the daemon still answers pings. Generous: a full
/// refresh from a slow server makes several calls of up to 30 s each.
const REQUEST_LIMIT: std::time::Duration = std::time::Duration::from_mins(5);

/// Requests that wait for a reply; `None` once the connection is gone.
type PendingMap = Mutex<Option<HashMap<u64, oneshot::Sender<Result<DaemonResponse, IpcError>>>>>;

/// `DaemonClient` over the Unix socket to a separate `ferrosonicd` process.
pub struct SocketClient {
    next_id: AtomicU64,
    writer_tx: mpsc::Sender<Frame>,
    pending: Arc<PendingMap>,
    event_tx: broadcast::Sender<DaemonEvent>,
    /// True while the daemon leaves pings unanswered: requests then fail at once.
    hung: AtomicBool,
}

impl SocketClient {
    async fn exchange(
        &self,
        req: DaemonRequest,
        limit: std::time::Duration,
    ) -> Result<DaemonResponse, IpcError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .await
            .as_mut()
            .ok_or(IpcError::Disconnected)?
            .insert(id, tx);
        let answer = tokio::time::timeout(limit, async {
            self.writer_tx
                .send(Frame::Request { id, req })
                .await
                .map_err(|_| IpcError::Disconnected)?;
            rx.await.map_err(|_| IpcError::Disconnected)?
        })
        .await
        .unwrap_or(Err(IpcError::NoReply));
        if answer.is_err() {
            if let Some(map) = self.pending.lock().await.as_mut() {
                map.remove(&id);
            }
        }
        answer
    }

    /// Ping once and update `hung`. Returns false when the connection is gone.
    async fn check_daemon(&self, missed: &mut u32) -> bool {
        match self.exchange(DaemonRequest::Ping, PING_INTERVAL).await {
            Err(IpcError::Disconnected) => return false,
            Err(IpcError::NoReply) => *missed += 1,
            Ok(_) | Err(_) => *missed = 0,
        }
        let hung = *missed >= MISSED_PINGS;
        if self.hung.swap(hung, Ordering::AcqRel) != hung {
            warn!(
                "Daemon {}",
                if hung {
                    "stopped answering"
                } else {
                    "answers again"
                }
            );
        }
        if hung {
            if let Some(map) = self.pending.lock().await.as_mut() {
                for (_, tx) in map.drain() {
                    let _ = tx.send(Err(IpcError::NoReply));
                }
            }
        }
        true
    }

    /// Connect to the daemon socket and spawn the reader/writer tasks.
    ///
    /// # Errors
    /// Returns an `IpcError` if the connection cannot be established.
    pub async fn connect(path: &Path) -> Result<Arc<Self>, IpcError> {
        let stream = UnixStream::connect(path).await?;
        let (read_half, mut write_half) = stream.into_split();

        let (writer_tx, mut writer_rx) = mpsc::channel::<Frame>(WRITER_QUEUE_DEPTH);
        let (event_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let pending: Arc<PendingMap> = Arc::new(Mutex::new(Some(HashMap::new())));

        let client = Arc::new(Self {
            next_id: AtomicU64::new(1),
            writer_tx,
            pending: pending.clone(),
            event_tx: event_tx.clone(),
            hung: AtomicBool::new(false),
        });

        tokio::spawn(async move {
            while let Some(frame) = writer_rx.recv().await {
                if let Err(e) = write_frame(&mut write_half, &frame).await {
                    error!("Socket write failed, terminating writer: {}", e);
                    break;
                }
            }
            let _ = write_half.shutdown().await;
        });

        let reader_pending = pending;
        let reader_events = event_tx;
        tokio::spawn(async move {
            let mut reader = read_half;
            loop {
                match read_frame_lenient(&mut reader).await {
                    Ok(FrameRead::Ok(Frame::Response { id, payload })) => {
                        let waiting = reader_pending
                            .lock()
                            .await
                            .as_mut()
                            .and_then(|map| map.remove(&id));
                        if let Some(tx) = waiting {
                            let result = payload.map_err(IpcError::Daemon);
                            let _ = tx.send(result);
                        } else {
                            warn!("Got response for unknown request id {}", id);
                        }
                    }
                    Ok(FrameRead::Ok(Frame::Event(ev))) => {
                        let _ = reader_events.send(ev);
                    }
                    Ok(FrameRead::Ok(Frame::Request { .. })) => {
                        warn!("Daemon sent a Request frame, ignoring");
                    }
                    Ok(FrameRead::UnknownResponse { id, body }) => {
                        warn!("Unknown response variant from daemon (id={}); resolving pending with Err: {}", id, body);
                        let waiting = reader_pending
                            .lock()
                            .await
                            .as_mut()
                            .and_then(|map| map.remove(&id));
                        if let Some(tx) = waiting {
                            let _ = tx.send(Err(IpcError::Daemon(format!(
                                "unknown response variant: {body}"
                            ))));
                        }
                    }
                    Ok(FrameRead::UnknownEvent { body }) => {
                        warn!("Unknown event variant from daemon, ignoring: {}", body);
                    }
                    Ok(FrameRead::UnknownRequest { id, .. }) => {
                        warn!("Daemon sent a Request frame (id={}), ignoring", id);
                    }
                    Err(FrameError::Closed) => {
                        debug!("Daemon socket closed cleanly");
                        break;
                    }
                    Err(e) => {
                        error!("Frame read error, terminating reader: {}", e);
                        break;
                    }
                }
            }
            // Taken, not emptied: a later request must fail, not wait forever.
            let waiting = reader_pending.lock().await.take();
            for (_, tx) in waiting.into_iter().flatten() {
                let _ = tx.send(Err(IpcError::Disconnected));
            }
        });

        // Keepalive: a Weak handle so this task never keeps the client alive.
        // Exits when the client is dropped or the connection is gone.
        let ping_client = Arc::downgrade(&client);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(PING_INTERVAL);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.tick().await;
            let mut missed = 0;
            loop {
                tick.tick().await;
                let Some(client) = ping_client.upgrade() else {
                    break;
                };
                if !client.check_daemon(&mut missed).await {
                    break;
                }
            }
        });

        Ok(client)
    }
}

#[async_trait]
impl DaemonClient for SocketClient {
    async fn request(&self, req: DaemonRequest) -> Result<DaemonResponse, IpcError> {
        if self.hung.load(Ordering::Acquire) {
            return Err(IpcError::NoReply);
        }
        self.exchange(req, REQUEST_LIMIT).await
    }

    fn subscribe(&self) -> broadcast::Receiver<DaemonEvent> {
        self.event_tx.subscribe()
    }
}
