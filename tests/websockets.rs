#![cfg(feature = "websockets")]
use futures_util::{SinkExt, StreamExt};
use nancyrx::{
    Authentication, Browser, Context, Host, Nancy, Pipeline, Principal, Response, StatusCode,
    WebSocketMessage, WebSocketOptions,
};
use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tokio_tungstenite::{
    WebSocketStream, client_async,
    tungstenite::{Error, client::IntoClientRequest},
};
fn app(options: WebSocketOptions, calls: Arc<AtomicUsize>) -> Nancy {
    Nancy::new("/").get("/ws",move|ctx:&Context|{
        let calls=calls.clone();ctx.websocket(options.clone(),move|mut socket,stop|async move{
            calls.fetch_add(1,Ordering::SeqCst);
            loop {tokio::select!{
                _=stop.cancelled()=>{let _=socket.close(None).await;break;},
                message=socket.next()=>match message{
                    Some(Ok(message))if message.is_text()||message.is_binary()=>{if socket.send(message).await.is_err(){break;}},
                    Some(Ok(message))if message.is_close()=>break,
                    Some(Ok(_))=>{},_=>break
                }
            }}
        })
    })
}
async fn connect(
    address: SocketAddr,
    headers: &[(&str, &str)],
) -> Result<(WebSocketStream<TcpStream>, http::Response<Option<Vec<u8>>>), Error> {
    let mut request = format!("ws://{address}/ws").into_client_request()?;
    for (name, value) in headers {
        request.headers_mut().insert(
            http::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
            value.parse().unwrap(),
        );
    }
    let stream = TcpStream::connect(address).await?;
    client_async(request, stream).await
}
async fn raw(address: SocketAddr, headers: &str) -> String {
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream
        .write_all(
            format!(
                "GET /ws HTTP/1.1\r\nHost: {address}\r\nConnection: Upgrade, close\r\n{headers}\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}
#[tokio::test]
async fn websocket_echo_negotiates_subprotocol_and_releases_connection_permits_on_disconnect() {
    let calls = Arc::new(AtomicUsize::new(0));
    let host = Host::new()
        .max_connections(1)
        .unwrap()
        .start(
            "127.0.0.1:0",
            app(
                WebSocketOptions::default().subprotocols(["chat"]).unwrap(),
                calls.clone(),
            ),
        )
        .await
        .unwrap();
    let (mut socket, response) =
        connect(host.address(), &[("sec-websocket-protocol", "other, chat")])
            .await
            .unwrap();
    assert_eq!(response.headers()["sec-websocket-protocol"], "chat");
    socket
        .send(WebSocketMessage::Text("hello".into()))
        .await
        .unwrap();
    assert_eq!(
        socket.next().await.unwrap().unwrap(),
        WebSocketMessage::Text("hello".into())
    );
    drop(socket);
    let (mut second, _) =
        tokio::time::timeout(Duration::from_secs(5), connect(host.address(), &[]))
            .await
            .unwrap()
            .unwrap();
    second
        .send(WebSocketMessage::Binary(vec![1, 2, 3].into()))
        .await
        .unwrap();
    assert_eq!(
        second.next().await.unwrap().unwrap(),
        WebSocketMessage::Binary(vec![1, 2, 3].into())
    );
    second.close(None).await.unwrap();
    drop(second);
    host.shutdown().await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}
#[tokio::test]
async fn websocket_authorization_runs_before_upgrade_and_origin_is_validated() {
    let calls = Arc::new(AtomicUsize::new(0));
    let app = app(WebSocketOptions::default(), calls.clone())
        .requires_authentication()
        .authentication(Authentication::stateless(|ctx| async move {
            Ok((ctx.header("authorization") == Some("Bearer test"))
                .then(|| Principal::authenticated("user")))
        }));
    let host = Host::new().start("127.0.0.1:0", app).await.unwrap();
    let error = connect(host.address(), &[]).await.unwrap_err();
    assert!(matches!(error,Error::Http(response)if response.status()==StatusCode::UNAUTHORIZED));
    let error = connect(
        host.address(),
        &[
            ("authorization", "Bearer test"),
            ("origin", "https://evil.test"),
        ],
    )
    .await
    .unwrap_err();
    assert!(matches!(error,Error::Http(response)if response.status()==StatusCode::FORBIDDEN));
    let origin = format!("http://{}", host.address());
    let (mut socket, _) = connect(
        host.address(),
        &[("authorization", "Bearer test"), ("origin", &origin)],
    )
    .await
    .unwrap();
    socket
        .send(WebSocketMessage::Text("authorized".into()))
        .await
        .unwrap();
    assert!(socket.next().await.unwrap().unwrap().is_text());
    socket.close(None).await.unwrap();
    drop(socket);
    host.shutdown().await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn shutdown_closes_upgraded_connections_and_ignored_shutdown_is_bounded() {
    let calls = Arc::new(AtomicUsize::new(0));
    let host = Host::new()
        .start("127.0.0.1:0", app(WebSocketOptions::default(), calls))
        .await
        .unwrap();
    let (mut socket, _) = connect(host.address(), &[]).await.unwrap();
    socket
        .send(WebSocketMessage::Text("ready".into()))
        .await
        .unwrap();
    socket.next().await.unwrap().unwrap();
    let report = host.shutdown().await.unwrap();
    assert_eq!(report.aborted, 0);
    assert!(socket.next().await.unwrap().unwrap().is_close());
    let entered = Arc::new(tokio::sync::Notify::new());
    let start = entered.clone();
    let host = Host::new()
        .drain_timeout(Duration::from_millis(10))
        .unwrap()
        .start(
            "127.0.0.1:0",
            Nancy::new("/").get("/ws", move |ctx: &Context| {
                let start = start.clone();
                ctx.websocket(
                    WebSocketOptions::default(),
                    move |_socket, _stop| async move {
                        start.notify_one();
                        std::future::pending::<()>().await;
                    },
                )
            }),
        )
        .await
        .unwrap();
    let (socket, _) = connect(host.address(), &[]).await.unwrap();
    entered.notified().await;
    let report = host.shutdown().await.unwrap();
    assert_eq!(report.aborted, 1);
    drop(socket);
}
#[tokio::test]
async fn invalid_handshakes_and_oversized_frames_do_not_run_application_protocol_code() {
    let calls = Arc::new(AtomicUsize::new(0));
    let host = Host::new()
        .start(
            "127.0.0.1:0",
            app(
                WebSocketOptions::default().limits(4, 4).unwrap(),
                calls.clone(),
            ),
        )
        .await
        .unwrap();
    for headers in [
        "Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: bad\r\n",
        "Upgrade: websocket\r\nSec-WebSocket-Version: 12\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n",
        "Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n",
    ] {
        assert!(
            raw(host.address(), headers)
                .await
                .starts_with("HTTP/1.1 400")
        );
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let (mut socket, _) = connect(host.address(), &[]).await.unwrap();
    socket
        .send(WebSocketMessage::Text("oversized".into()))
        .await
        .unwrap();
    assert!(!matches!(
        socket.next().await,
        Some(Ok(WebSocketMessage::Text(_)))
    ));
    drop(socket);
    host.shutdown().await.unwrap();
    assert!(WebSocketOptions::default().limits(0, 0).is_err());
    assert!(
        WebSocketOptions::default()
            .allowed_origins(["null"])
            .is_err()
    );
    assert!(
        WebSocketOptions::default()
            .subprotocols(["bad protocol"])
            .is_err()
    );
}
#[tokio::test]
async fn after_hooks_can_cancel_an_upgrade_without_spawning_its_callback() {
    let calls = Arc::new(AtomicUsize::new(0));
    let pipeline = Pipeline::new()
        .after("replace", |_: &Context, response: &mut Response| {
            *response.status_mut() = StatusCode::OK;
            response
                .headers_mut()
                .insert("connection", "close".parse().unwrap());
            response.headers_mut().remove("upgrade");
            response.headers_mut().remove("sec-websocket-accept");
        })
        .unwrap();
    let host = Host::new()
        .start(
            "127.0.0.1:0",
            app(WebSocketOptions::default(), calls.clone()).global_pipeline(pipeline),
        )
        .await
        .unwrap();
    let error = connect(host.address(), &[]).await.unwrap_err();
    assert!(matches!(error,Error::Http(response)if response.status()==StatusCode::OK));
    host.shutdown().await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn in_memory_clients_report_host_upgrade_capability_as_unavailable() {
    let browser = Browser::new(app(
        WebSocketOptions::default(),
        Arc::new(AtomicUsize::new(0)),
    ));
    browser
        .get("/ws")
        .header("connection", "upgrade")
        .header("upgrade", "websocket")
        .header("sec-websocket-version", "13")
        .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test]
async fn pass_through_discards_tentative_upgrade_and_preserves_request_for_fallback() {
    use nancyrx::IntoResponse;
    let calls = Arc::new(AtomicUsize::new(0));
    let fallback = tower::service_fn(|request: hyper::Request<hyper::body::Bytes>| async move {
        assert_eq!(request.uri().path(), "/ws");
        Ok::<_, std::convert::Infallible>("fallback".into_response())
    });
    let service = app(WebSocketOptions::default(), calls.clone())
        .pass_through(fallback)
        .statuses([StatusCode::SWITCHING_PROTOCOLS]);
    let host = Host::new().start("127.0.0.1:0", service).await.unwrap();
    assert!(
        matches!(connect(host.address(),&[]).await.unwrap_err(),Error::Http(response)if response.status()==StatusCode::OK)
    );
    host.shutdown().await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn websocket_options_allow_explicit_origins_and_normalize_default_ports() {
    let calls = Arc::new(AtomicUsize::new(0));
    let host = Host::new()
        .start(
            "127.0.0.1:0",
            app(
                WebSocketOptions::default()
                    .allowed_origins(["https://PUBLIC.test:443"])
                    .unwrap(),
                calls.clone(),
            ),
        )
        .await
        .unwrap();
    let (mut socket, _) = connect(host.address(), &[("origin", "https://public.test")])
        .await
        .unwrap();
    socket
        .send(WebSocketMessage::Text("origin".into()))
        .await
        .unwrap();
    assert!(socket.next().await.unwrap().unwrap().is_text());
    socket.close(None).await.unwrap();
    drop(socket);
    let error = connect(host.address(), &[("origin", "https://public.test/path")])
        .await
        .unwrap_err();
    assert!(matches!(error,Error::Http(response)if response.status()==StatusCode::BAD_REQUEST));
    host.shutdown().await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
