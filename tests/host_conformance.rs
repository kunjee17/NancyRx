use http_body_util::BodyExt;
use hyper::{Request, body::Bytes};
use hyper_util::rt::TokioIo;
use nancyrx::{
    Body, Browser, BrowserResponse, Context, CookieSettings, Host, Method, Nancy,
    RouteConfiguration,
};
use std::{convert::Infallible, net::SocketAddr};
fn application() -> Nancy {
    Nancy::new("/")
        .routing_config(RouteConfiguration {
            application_base: "/app".into(),
            ..Default::default()
        })
        .get("/capture/{value}", |ctx: &Context| {
            format!(
                "{}|{}|{}|{:?}",
                ctx.params["value"],
                ctx.raw_query().unwrap_or(""),
                ctx.query.get("q").unwrap_or(""),
                ctx.version()
            )
        })
        .post("/body", |ctx: &Context| ctx.body().clone())
        .get("/cookies", |ctx: &Context| {
            ctx.set_cookie(&CookieSettings::new("first"), "one", None)
                .unwrap();
            ctx.set_cookie(&CookieSettings::new("second"), "two", None)
                .unwrap();
            "cookies"
        })
        .get("/stream", || {
            nancyrx::Response::new(Body::stream(futures_util::stream::iter([
                Ok::<_, Infallible>(Bytes::from_static(b"stream")),
                Ok(Bytes::from_static(b"ed")),
            ])))
        })
}
async fn network(address: SocketAddr, method: Method, path: &str, body: Body) -> BrowserResponse {
    let stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    let task = tokio::spawn(async move {
        connection.await.unwrap();
    });
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost")
        .header("connection", "close")
        .body(body)
        .unwrap();
    let response = sender.send_request(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    task.await.unwrap();
    BrowserResponse {
        status: parts.status,
        headers: parts.headers,
        body,
        extensions: parts.extensions,
    }
}
#[tokio::test]
async fn memory_and_real_http_share_request_response_and_subpath_contracts() {
    let app = application();
    let browser = Browser::new(app.clone());
    let host = Host::new().start("127.0.0.1:0", app).await.unwrap();
    for (method, path, body) in [
        (Method::GET, "/app/capture/a%2Fb?q=a%20b%2Bc", ""),
        (Method::HEAD, "/app/capture/test?q=x", ""),
        (Method::OPTIONS, "/app/capture/test", ""),
        (Method::GET, "/app/cookies", ""),
        (Method::GET, "/app/stream", ""),
        (Method::POST, "/app/body", "chunked payload"),
        (Method::GET, "/app/missing", ""),
    ] {
        let memory = browser
            .request(method.clone(), path)
            .body(body)
            .send()
            .await
            .unwrap();
        let chunks = Body::stream(futures_util::stream::iter([Ok::<_, Infallible>(
            Bytes::copy_from_slice(body.as_bytes()),
        )]));
        let wire = network(host.address(), method, path, chunks).await;
        assert_eq!(memory.status, wire.status, "{path}");
        assert_eq!(memory.body, wire.body, "{path}");
        for name in ["content-type", "allow", "cache-control"] {
            assert_eq!(
                memory.headers.get(name),
                wire.headers.get(name),
                "{path}: {name}"
            );
        }
        assert_eq!(
            memory
                .headers
                .get_all("set-cookie")
                .iter()
                .collect::<Vec<_>>(),
            wire.headers
                .get_all("set-cookie")
                .iter()
                .collect::<Vec<_>>()
        );
    }
    host.shutdown().await.unwrap();
}
#[tokio::test]
async fn client_disconnect_releases_stream_and_request_cancellation() {
    use std::{
        pin::Pin,
        sync::Arc,
        task::{Context as TaskContext, Poll},
    };
    struct Stream {
        dropped: Arc<tokio::sync::Notify>,
    }
    impl futures_util::Stream for Stream {
        type Item = Result<Bytes, Infallible>;
        fn poll_next(self: Pin<&mut Self>, _: &mut TaskContext<'_>) -> Poll<Option<Self::Item>> {
            Poll::Ready(Some(Ok(Bytes::from(vec![0; 65536]))))
        }
    }
    impl Drop for Stream {
        fn drop(&mut self) {
            self.dropped.notify_one();
        }
    }
    let dropped = Arc::new(tokio::sync::Notify::new());
    let notification = dropped.clone();
    let host = Host::new()
        .start(
            "127.0.0.1:0",
            Nancy::new("/").get("/", move || {
                nancyrx::Response::new(Body::stream(Stream {
                    dropped: notification.clone(),
                }))
            }),
        )
        .await
        .unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake::<_, Body>(TokioIo::new(
        tokio::net::TcpStream::connect(host.address())
            .await
            .unwrap(),
    ))
    .await
    .unwrap();
    let task = tokio::spawn(connection);
    let mut response = sender
        .send_request(
            Request::builder()
                .uri("/")
                .header("host", "localhost")
                .body(Body::new(Bytes::new()))
                .unwrap(),
        )
        .await
        .unwrap();
    response.body_mut().frame().await.unwrap().unwrap();
    drop(response);
    drop(sender);
    task.abort();
    let _ = task.await;
    tokio::time::timeout(std::time::Duration::from_secs(5), dropped.notified())
        .await
        .unwrap();
    host.shutdown().await.unwrap();
}
