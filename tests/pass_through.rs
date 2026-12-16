use hyper::{Request, body::Bytes};
use nancyrx::{
    Browser, Context, CookieSettings, Environment, Favicon, IntoResponse, Nancy, Pipeline,
    RequestControl, Response, StaticContent, StatusCode, TransportConfiguration,
};
use std::{
    convert::Infallible,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context as TaskContext, Poll},
};
use tower::Service;
struct Fallback {
    calls: Arc<AtomicUsize>,
    ready: bool,
}
impl Clone for Fallback {
    fn clone(&self) -> Self {
        Self {
            calls: self.calls.clone(),
            ready: false,
        }
    }
}
impl Service<Request<Bytes>> for Fallback {
    type Response = Response;
    type Error = Infallible;
    type Future = std::future::Ready<Result<Response, Infallible>>;
    fn poll_ready(&mut self, _: &mut TaskContext<'_>) -> Poll<Result<(), Infallible>> {
        self.ready = true;
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, request: Request<Bytes>) -> Self::Future {
        assert!(self.ready);
        self.ready = false;
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert!(
            !request
                .extensions()
                .get::<RequestControl>()
                .is_some_and(|control| control.cancellation_token().is_cancelled())
        );
        std::future::ready(Ok(format!(
            "{}|{}|{}",
            request.uri(),
            request
                .headers()
                .get("x-original")
                .and_then(|v| v.to_str().ok())
                .unwrap_or(""),
            String::from_utf8_lossy(request.body())
        )
        .into_response()))
    }
}
fn fallback() -> (Fallback, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    (
        Fallback {
            calls: calls.clone(),
            ready: false,
        },
        calls,
    )
}
#[tokio::test]
async fn unmatched_requests_retain_original_body_headers_query_extensions_and_readiness() {
    let (fallback, calls) = fallback();
    let control = RequestControl::default();
    let browser = Browser::new(
        Nancy::new("/")
            .get("/matched", || "nancy")
            .pass_through(fallback),
    );
    browser
        .get("/matched")
        .send()
        .await
        .unwrap()
        .assert_body("nancy");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    browser
        .request(hyper::Method::POST, "/missing?q=a%20b")
        .header("x-original", "yes")
        .body("nonseekable data")
        .extension(control.clone())
        .send()
        .await
        .unwrap()
        .assert_body("http://localhost/missing?q=a%20b|yes|nonseekable data");
    assert!(!control.cancellation_token().is_cancelled());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn selected_status_or_custom_predicate_discards_tentative_headers_cookies_and_body() {
    let (fallback, calls) = fallback();
    let pipeline = Pipeline::new()
        .after("tentative", |ctx: &Context, response: &mut Response| {
            ctx.set_cookie(&CookieSettings::new("tentative"), "secret", None)
                .unwrap();
            response
                .headers_mut()
                .insert("x-tentative", "yes".parse().unwrap());
        })
        .unwrap();
    let app = Nancy::new("/")
        .global_pipeline(pipeline)
        .get("/", || StatusCode::IM_A_TEAPOT)
        .pass_through(fallback)
        .statuses([StatusCode::IM_A_TEAPOT]);
    let response = Browser::new(app).get("/").send().await.unwrap();
    response.assert_body("http://localhost/||");
    assert!(!response.headers.contains_key("set-cookie"));
    assert!(!response.headers.contains_key("x-tentative"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let (fallback, _) = self::fallback();
    let app = Nancy::new("/")
        .get("/", || "discard")
        .pass_through(fallback)
        .when(|request, _| request.headers().contains_key("x-fallback"));
    Browser::new(app)
        .get("/")
        .header("x-fallback", "yes")
        .send()
        .await
        .unwrap()
        .assert_body("http://localhost/||");
}
#[tokio::test]
async fn static_success_is_terminal_and_body_limit_is_not_bypassed() {
    let content = StaticContent::empty()
        .favicon(Favicon::Disabled)
        .embedded(
            "/assets",
            [("hello.txt".into(), Bytes::from_static(b"asset"))],
        )
        .unwrap();
    let (fallback, calls) = fallback();
    let browser = Browser::new(
        Nancy::new("/")
            .static_content(content)
            .unwrap()
            .pass_through(fallback),
    );
    browser
        .get("/assets/hello.txt")
        .send()
        .await
        .unwrap()
        .assert_body("asset");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let (fallback, calls) = self::fallback();
    let environment = Environment::builder()
        .replace(TransportConfiguration { max_body_bytes: 2 })
        .unwrap()
        .build()
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .environment(environment)
            .unwrap()
            .pass_through(fallback),
    );
    browser
        .request(hyper::Method::POST, "/")
        .body("large")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn network_chunked_body_is_replayed_once_to_the_ready_fallback() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (fallback, calls) = fallback();
    let host = nancyrx::Host::new()
        .start("127.0.0.1:0", Nancy::new("/").pass_through(fallback))
        .await
        .unwrap();
    let mut stream = tokio::net::TcpStream::connect(host.address())
        .await
        .unwrap();
    stream.write_all(b"POST /missing?q=a%20b HTTP/1.1\r\nHost: localhost\r\nX-Original: yes\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n").await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.ends_with("/missing?q=a%20b|yes|hello world"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    host.shutdown().await.unwrap();
}
