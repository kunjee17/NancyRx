use nancyrx::{ConnectionInfo, Context, Host, HostError, Nancy};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Notify,
};
async fn request(address: std::net::SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream
        .write_all(
            format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}
#[tokio::test]
async fn start_stop_repeat_and_verified_peer_metadata() {
    for _ in 0..2 {
        let host = Host::new()
            .start(
                "127.0.0.1:0",
                Nancy::new("/").get("/", |ctx: &Context| {
                    let info = ctx.extension::<ConnectionInfo>().unwrap();
                    assert!(info.peer.ip().is_loopback());
                    assert!(info.local.ip().is_loopback());
                    "hello"
                }),
            )
            .await
            .unwrap();
        let address = host.address();
        let response = request(address, "/").await;
        assert!(response.ends_with("hello"));
        let report = host.shutdown().await.unwrap();
        assert_eq!(report.accepted, 1);
        assert_eq!(report.completed, 1);
        assert_eq!(report.aborted, 0);
        assert!(TcpStream::connect(address).await.is_err());
    }
}
#[tokio::test]
async fn shutdown_drains_inflight_request_instead_of_aborting_it() {
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let started = entered.clone();
    let go = release.clone();
    let app = Nancy::new("/").get_async("/", move || {
        let started = started.clone();
        let go = go.clone();
        async move {
            started.notify_one();
            go.notified().await;
            "completed"
        }
    });
    let host = Host::new().start("127.0.0.1:0", app).await.unwrap();
    let address = host.address();
    let client = tokio::spawn(request(address, "/"));
    entered.notified().await;
    host.shutdown_signal().cancel();
    release.notify_one();
    let report = host.shutdown().await.unwrap();
    assert!(client.await.unwrap().ends_with("completed"));
    assert_eq!(report.aborted, 0);
}
#[tokio::test]
async fn drain_deadline_aborts_stuck_requests_and_reports_without_payloads() {
    let errors = Arc::new(Mutex::new(Vec::new()));
    let events = errors.clone();
    let entered = Arc::new(Notify::new());
    let started = entered.clone();
    let app = Nancy::new("/").get_async("/", move || {
        let started = started.clone();
        async move {
            started.notify_one();
            std::future::pending::<()>().await;
            "never"
        }
    });
    let host = Host::new()
        .drain_timeout(Duration::from_millis(10))
        .unwrap()
        .on_error(move |error| events.lock().unwrap().push(error))
        .start("127.0.0.1:0", app)
        .await
        .unwrap();
    let address = host.address();
    let client = tokio::spawn(async move {
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes).await;
    });
    entered.notified().await;
    let report = host.shutdown().await.unwrap();
    client.await.unwrap();
    assert_eq!(report.aborted, 1);
    assert!(errors.lock().unwrap().contains(&HostError::DrainTimeout));
}
#[tokio::test]
async fn startup_and_configuration_errors_are_explicit() {
    assert!(Host::new().max_connections(0).is_err());
    assert!(Host::new().drain_timeout(Duration::ZERO).is_err());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    assert!(
        Host::new()
            .start(listener.local_addr().unwrap(), Nancy::new("/"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn connection_limit_waits_for_capacity_and_shutdown_cancels_pending_accept() {
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let started = entered.clone();
    let go = release.clone();
    let app = Nancy::new("/").get_async("/", move || {
        let started = started.clone();
        let go = go.clone();
        async move {
            started.notify_one();
            go.notified().await;
            "done"
        }
    });
    let host = Host::new()
        .max_connections(1)
        .unwrap()
        .start("127.0.0.1:0", app)
        .await
        .unwrap();
    let first = tokio::spawn(request(host.address(), "/"));
    entered.notified().await;
    let mut second = TcpStream::connect(host.address()).await.unwrap();
    second
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(30), entered.notified())
            .await
            .is_err()
    );
    host.shutdown_signal().cancel();
    release.notify_one();
    let report = host.shutdown().await.unwrap();
    assert!(first.await.unwrap().ends_with("done"));
    assert_eq!(report.accepted, 1);
    assert_eq!(report.aborted, 0);
}
#[tokio::test]
async fn protocol_errors_notify_host_without_killing_listener() {
    let errors = Arc::new(Mutex::new(Vec::new()));
    let events = errors.clone();
    let host = Host::new()
        .on_error(move |error| events.lock().unwrap().push(error))
        .start("127.0.0.1:0", Nancy::new("/").get("/", || "ok"))
        .await
        .unwrap();
    let mut stream = TcpStream::connect(host.address()).await.unwrap();
    stream.write_all(b"INVALID HTTP\r\n\r\n").await.unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    assert!(request(host.address(), "/").await.ends_with("ok"));
    host.shutdown().await.unwrap();
    assert!(errors.lock().unwrap().contains(&HostError::Connection));
}
#[tokio::test]
async fn native_host_preserves_http10_version() {
    let host = Host::new()
        .start(
            "127.0.0.1:0",
            Nancy::new("/").get("/", |ctx: &Context| format!("{:?}", ctx.version())),
        )
        .await
        .unwrap();
    let mut stream = TcpStream::connect(host.address()).await.unwrap();
    stream.write_all(b"GET / HTTP/1.0\r\n\r\n").await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.ends_with("HTTP/1.0"));
    host.shutdown().await.unwrap();
}
