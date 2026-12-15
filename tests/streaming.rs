use futures_util::{Stream, stream};
use http_body_util::BodyExt;
use hyper::{
    Request,
    body::{Body as _, Bytes},
};
use nancyrx::{Body, Browser, CancellationToken, Nancy, RequestControl, Response, materialize};
use std::{
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll},
};
use tower::ServiceExt;
struct Probe {
    polled: Arc<AtomicUsize>,
    dropped: Arc<AtomicUsize>,
    pending: bool,
}
impl Drop for Probe {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}
impl Stream for Probe {
    type Item = Result<Bytes, std::io::Error>;
    fn poll_next(self: Pin<&mut Self>, _: &mut Context) -> Poll<Option<Self::Item>> {
        self.polled.fetch_add(1, Ordering::SeqCst);
        if self.pending {
            Poll::Pending
        } else {
            Poll::Ready(Some(Ok(Bytes::from(vec![b'x'; 64 * 1024]))))
        }
    }
}
#[tokio::test]
async fn streams_are_lazy_bounded_by_demand_and_drop_resources_on_head_and_disconnect() {
    let polls = Arc::new(AtomicUsize::new(0));
    let drops = Arc::new(AtomicUsize::new(0));
    let (a, b) = (polls.clone(), drops.clone());
    let app = Nancy::new("/").get("/", move || {
        Response::new(Body::stream(Probe {
            polled: a.clone(),
            dropped: b.clone(),
            pending: false,
        }))
    });
    let head = app
        .clone()
        .oneshot(Request::builder().method("HEAD").uri("/").body(()).unwrap())
        .await
        .unwrap();
    assert!(head.body().is_end_stream());
    assert!(!head.headers().contains_key("content-length"));
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    let mut response = app.oneshot(Request::new(())).await.unwrap();
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    for _ in 0..2 {
        assert_eq!(
            response
                .body_mut()
                .frame()
                .await
                .unwrap()
                .unwrap()
                .into_data()
                .unwrap()
                .len(),
            64 * 1024
        );
    }
    assert_eq!(polls.load(Ordering::SeqCst), 2);
    drop(response);
    assert_eq!(drops.load(Ordering::SeqCst), 2);
}
#[tokio::test]
async fn factories_are_deferred_and_materialization_is_explicit_and_bounded() {
    let made = Arc::new(AtomicUsize::new(0));
    let a = made.clone();
    let app = Nancy::new("/").get("/", move || {
        let a = a.clone();
        Response::new(Body::factory(move || {
            a.fetch_add(1, Ordering::SeqCst);
            Ok::<_, std::io::Error>(stream::iter([
                Ok(Bytes::from_static(b"one")),
                Ok(Bytes::from_static(b"two")),
            ]))
        }))
    });
    app.clone()
        .oneshot(Request::builder().method("HEAD").uri("/").body(()).unwrap())
        .await
        .unwrap();
    assert_eq!(made.load(Ordering::SeqCst), 0);
    let response = materialize(app.clone().oneshot(Request::new(())).await.unwrap(), 6)
        .await
        .unwrap();
    assert_eq!(response.headers()["content-length"], "6");
    assert_eq!(
        response.into_body().collect().await.unwrap().to_bytes(),
        "onetwo"
    );
    assert_eq!(made.load(Ordering::SeqCst), 1);
    assert!(
        materialize(app.oneshot(Request::new(())).await.unwrap(), 5)
            .await
            .is_err()
    );
    let body = Body::factory(
        || -> Result<stream::Empty<Result<Bytes, std::io::Error>>, std::io::Error> {
            panic!("private factory")
        },
    );
    assert!(body.collect().await.is_err());
}
#[tokio::test(start_paused = true)]
async fn cancellation_and_deadlines_drop_pending_bodies_after_headers() {
    for deadline in [false, true] {
        let polls = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        let (a, b) = (polls.clone(), drops.clone());
        let token = CancellationToken::new();
        let mut control = RequestControl::new(token.clone());
        if deadline {
            control = control
                .with_deadline(tokio::time::Instant::now() + std::time::Duration::from_secs(1));
        }
        let app = Nancy::new("/").get("/", move || {
            Response::new(Body::stream(Probe {
                polled: a.clone(),
                dropped: b.clone(),
                pending: true,
            }))
        });
        let mut response = app
            .oneshot(
                Request::builder()
                    .uri("/")
                    .extension(control)
                    .body(())
                    .unwrap(),
            )
            .await
            .unwrap();
        if deadline {
            tokio::time::advance(std::time::Duration::from_secs(2)).await;
        } else {
            token.cancel();
        }
        assert!(response.body_mut().frame().await.unwrap().is_err());
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}
#[tokio::test]
async fn body_failures_propagate_to_client_and_files_are_opened_lazily() {
    let browser = Browser::new(Nancy::new("/").get("/", || {
        Response::new(Body::stream(stream::iter([
            Ok(Bytes::from_static(b"partial")),
            Err(std::io::Error::other("read failure")),
        ])))
    }));
    assert!(matches!(
        browser.get("/").send().await,
        Err(nancyrx::BrowserError::Body(_))
    ));
    let path = std::env::temp_dir().join(format!("nancyrx-stream-{}", std::process::id()));
    tokio::fs::write(&path, b"file bytes").await.unwrap();
    let response = nancyrx::file(&path, "text/plain").await.unwrap();
    assert_eq!(response.headers()["content-length"], "10");
    assert_eq!(
        response.into_body().collect().await.unwrap().to_bytes(),
        "file bytes"
    );
    let response = nancyrx::file(&path, "text/plain").await.unwrap();
    tokio::fs::remove_file(&path).await.unwrap();
    assert!(response.into_body().collect().await.is_err());
    assert!(nancyrx::file(&path, "text/plain").await.is_err());
    assert!(
        nancyrx::file(std::env::temp_dir(), "text/plain")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn native_http_streams_exact_chunks_and_drops_resources_on_early_disconnect() {
    use std::io::{Read, Write};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let dropped = Arc::new(AtomicUsize::new(0));
    let drop_observer = dropped.clone();
    struct Resource(Arc<AtomicUsize>);
    impl Drop for Resource {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let app = Nancy::new("/")
        .get("/", || {
            Response::new(Body::stream(stream::iter([
                Ok::<_, std::io::Error>(Bytes::from_static(b"one")),
                Ok(Bytes::from_static(b"two")),
            ])))
        })
        .get("/large", move || {
            let resource = Resource(drop_observer.clone());
            Response::new(Body::stream(stream::unfold(
                resource,
                |resource| async move {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    Some((
                        Ok::<_, std::io::Error>(Bytes::from(vec![b'x'; 64 * 1024])),
                        resource,
                    ))
                },
            )))
        });
    let server = tokio::spawn(nancyrx::serve(listener, app));
    let raw = tokio::task::spawn_blocking(move || {
        let mut connection = std::net::TcpStream::connect(address).unwrap();
        connection
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        connection
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut raw = String::new();
        connection.read_to_string(&mut raw).unwrap();
        let mut early = std::net::TcpStream::connect(address).unwrap();
        early
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        early
            .write_all(b"GET /large HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut buf = [0; 1024];
        assert!(early.read(&mut buf).unwrap() > 0);
        drop(early);
        raw
    })
    .await
    .unwrap();
    assert!(raw.starts_with("HTTP/1.1 200 OK"));
    let body = raw.split_once("\r\n\r\n").unwrap().1;
    assert_eq!(body, "3\r\none\r\n3\r\ntwo\r\n0\r\n\r\n");
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while dropped.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    server.abort();
    let _ = server.await;
}
