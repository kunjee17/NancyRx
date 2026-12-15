use std::future::Future;
use std::io::{Read, Write};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use hyper::Request;
use nancyrx::{Nancy, Response, serve};
use tokio::net::TcpListener;
use tower::{Service, ServiceExt};

struct Gate {
    inner: Nancy,
    polls: Arc<AtomicUsize>,
    calls: Arc<AtomicUsize>,
    pending: bool,
    ready: bool,
    fail_ready: bool,
}

impl Clone for Gate {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            polls: Arc::clone(&self.polls),
            calls: Arc::clone(&self.calls),
            pending: true,
            ready: false,
            fail_ready: self.fail_ready,
        }
    }
}

impl<B: nancyrx::RequestBody> Service<Request<B>> for Gate {
    type Response = Response;
    type Error = std::io::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.polls.fetch_add(1, Ordering::Relaxed);
        if self.fail_ready {
            return Poll::Ready(Err(std::io::Error::other("readiness failed")));
        }
        if self.pending {
            self.pending = false;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        self.ready = true;
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request<B>) -> Self::Future {
        assert!(
            self.ready,
            "the same service instance must become ready before call"
        );
        self.ready = false;
        self.pending = true;
        self.calls.fetch_add(1, Ordering::Relaxed);
        if request.headers().contains_key("x-fail") {
            return Box::pin(std::future::ready(Err(std::io::Error::other(
                "middleware failed",
            ))));
        }
        let response = self.inner.call(request);
        Box::pin(async move { response.await.map_err(|never| match never {}) })
    }
}

fn gate() -> Gate {
    Gate {
        inner: Nancy::new("/").get("/", || "Hello, world!\n"),
        polls: Arc::new(AtomicUsize::new(0)),
        calls: Arc::new(AtomicUsize::new(0)),
        pending: true,
        ready: false,
        fail_ready: false,
    }
}

#[tokio::test]
async fn clones_are_polled_for_readiness_and_call_errors_propagate() {
    fn send_sync_clone<T: Send + Sync + Clone + 'static>(_: &T) {}
    let app = gate();
    send_sync_clone(&app.inner);
    assert!(app.clone().oneshot(Request::new(())).await.is_ok());
    let request = Request::builder().header("x-fail", "yes").body(()).unwrap();
    assert_eq!(
        app.clone().oneshot(request).await.unwrap_err().to_string(),
        "middleware failed"
    );
    assert_eq!(app.calls.load(Ordering::Relaxed), 2);
    assert!(app.polls.load(Ordering::Relaxed) >= 4);
}

#[tokio::test]
async fn readiness_errors_do_not_call_the_service() {
    let mut app = gate();
    app.fail_ready = true;
    let calls = Arc::clone(&app.calls);
    assert_eq!(
        app.oneshot(Request::new(())).await.unwrap_err().to_string(),
        "readiness failed"
    );
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn native_host_supports_fallible_middleware_and_recovers_for_new_connections() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = gate();
    let calls = Arc::clone(&app.calls);
    let server = tokio::spawn(serve(listener, app));
    let result = tokio::task::spawn_blocking(move || {
        let mut responses = Vec::new();
        for extra in ["x-fail: yes\r\n", ""] {
            let mut stream =
                std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .write_all(
                    format!(
                        "GET / HTTP/1.1\r\nHost: localhost\r\n{extra}Connection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .unwrap();
            let mut response = String::new();
            if let Err(error) = stream.read_to_string(&mut response) {
                assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
            }
            responses.push(response);
        }
        responses
    })
    .await;
    server.abort();
    let _ = server.await;
    let responses = result.unwrap();
    assert!(
        responses[0].is_empty(),
        "a transport service error does not invent an HTTP response"
    );
    assert!(responses[1].starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(responses[1].ends_with("Hello, world!\n"));
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}
