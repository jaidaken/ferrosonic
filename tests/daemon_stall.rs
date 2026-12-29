//! A hung daemon is told apart from a slow one, and connections are reused.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::TestDaemon;
use ferrosonic::ipc::client::DaemonClient;
use ferrosonic::ipc::frame::{read_frame, write_frame, Frame};
use ferrosonic::ipc::protocol::{DaemonRequest, DaemonResponse, IpcError};
use ferrosonic::ipc::server::serve;
use ferrosonic::ipc::SocketClient;
use serial_test::serial;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UnixListener, UnixStream};

type R = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn a_hung_daemon_fails_requests_and_recovers() -> R {
    let dir = common::tempdir();
    let path = dir.path().join("hung.sock");
    let listener = UnixListener::bind(&path)?;
    let client = SocketClient::connect(&path).await?;
    let (mut daemon, _) = listener.accept().await?;

    let waited = tokio::time::timeout(
        Duration::from_secs(30),
        client.request(DaemonRequest::RefreshStarred),
    )
    .await?;
    assert!(matches!(waited, Err(IpcError::NoReply)), "{waited:?}");
    let next = tokio::time::timeout(
        Duration::from_millis(200),
        client.request(DaemonRequest::Next),
    )
    .await?;
    assert!(
        matches!(next, Err(IpcError::NoReply)),
        "fails at once: {next:?}"
    );

    let answering = tokio::spawn(async move {
        while let Ok(Frame::Request { id, .. }) = read_frame(&mut daemon).await {
            let payload = Ok(DaemonResponse::Pong);
            if write_frame(&mut daemon, &Frame::Response { id, payload })
                .await
                .is_err()
            {
                break;
            }
        }
    });
    tokio::time::timeout(Duration::from_secs(20), async {
        while client.request(DaemonRequest::Next).await.is_err() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await?;
    answering.abort();
    Ok(())
}

#[tokio::test]
async fn a_request_after_the_daemon_left_fails() -> R {
    let dir = common::tempdir();
    let path = dir.path().join("gone.sock");
    let listener = UnixListener::bind(&path)?;
    let client = SocketClient::connect(&path).await?;
    drop(listener.accept().await?);
    tokio::time::sleep(Duration::from_millis(100)).await;
    for _ in 0..3 {
        let r = tokio::time::timeout(Duration::from_secs(2), client.request(DaemonRequest::Next))
            .await?;
        assert!(matches!(r, Err(IpcError::Disconnected)), "{r:?}");
    }
    Ok(())
}

#[tokio::test]
#[serial]
async fn a_slow_request_does_not_hold_up_the_ping() -> R {
    let td = TestDaemon::new().await;
    td.fake_subsonic
        .expect_starred_with_delay(&["a"], 1500)
        .await;
    let path = td.config_dir.path().join("slow.sock");
    let (core, at) = (td.core.clone(), path.clone());
    let server = tokio::spawn(async move { serve(core, &at).await });
    let mut stream = loop {
        if let Ok(s) = UnixStream::connect(&path).await {
            break s;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let slow = Frame::Request {
        id: 1,
        req: DaemonRequest::RefreshStarred,
    };
    let ping = Frame::Request {
        id: 2,
        req: DaemonRequest::Ping,
    };
    write_frame(&mut stream, &slow).await?;
    write_frame(&mut stream, &ping).await?;
    let mut order = Vec::new();
    while order.len() < 2 {
        if let Frame::Response { id, .. } = read_frame(&mut stream).await? {
            order.push(id);
        }
    }
    assert_eq!(order, [2, 1], "the ping is answered while the refresh runs");
    server.abort();
    Ok(())
}

#[tokio::test]
#[serial]
async fn connection_tests_share_one_connection() -> R {
    const BODY: &str = r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#;
    let td = TestDaemon::new().await;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let opened = Arc::new(AtomicUsize::new(0));
    let count = opened.clone();
    let server = tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                while matches!(tcp.read(&mut buf).await, Ok(1..)) {
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{BODY}",
                        BODY.len()
                    );
                    if tcp.write_all(reply.as_bytes()).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    for _ in 0..3 {
        let (ok, message) = td.core.test_server_connection(&url, "u", &"p".into()).await;
        assert!(ok, "{message}");
    }
    assert_eq!(opened.load(Ordering::SeqCst), 1);
    server.abort();
    Ok(())
}
