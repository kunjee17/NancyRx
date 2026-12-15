use hyper::{Request, body::Bytes};
use nancyrx::{
    BindingError, Browser, Context, Environment, Method, MultipartConfiguration, MultipartData,
    Nancy, StatusCode,
};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tower::ServiceExt;
type Part<'a> = (&'a str, Option<&'a str>, &'a [u8]);
fn body(parts: &[Part<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, file, bytes) in parts {
        body.extend_from_slice(
            format!("--BOUNDARY\r\nContent-Disposition: form-data; name=\"{name}\"").as_bytes(),
        );
        if let Some(file) = file {
            body.extend_from_slice(
                format!("; filename=\"{file}\"\r\nContent-Type: application/octet-stream")
                    .as_bytes(),
            );
        }
        body.extend_from_slice(b"\r\n\r\n");
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(b"--BOUNDARY--\r\n");
    body
}
const MEDIA: &str = "multipart/form-data; boundary=BOUNDARY";

struct PartialBody {
    first: Option<Bytes>,
    entered: Arc<tokio::sync::Notify>,
    dropped: Arc<std::sync::atomic::AtomicUsize>,
}
impl hyper::body::Body for PartialBody {
    type Data = Bytes;
    type Error = std::io::Error;
    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, Self::Error>>> {
        if let Some(bytes) = self.first.take() {
            return std::task::Poll::Ready(Some(Ok(hyper::body::Frame::data(bytes))));
        }
        self.entered.notify_one();
        std::task::Poll::Pending
    }
}
impl Drop for PartialBody {
    fn drop(&mut self) {
        self.dropped
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}
#[tokio::test]
async fn cancellation_during_an_incomplete_nonseekable_upload_drops_the_source() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let dropped = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let token = nancyrx::CancellationToken::new();
    let source = PartialBody { first: Some(Bytes::from_static(b"--BOUNDARY\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"a.txt\"\r\n\r\npartial")), entered: entered.clone(), dropped: dropped.clone() };
    let app = Nancy::new("/").post("/", || -> &'static str {
        panic!("incomplete upload dispatched");
    });
    let request = Request::builder()
        .method(Method::POST)
        .header("content-type", MEDIA)
        .extension(nancyrx::RequestControl::new(token.clone()))
        .body(nancyrx::HttpBody(source))
        .unwrap();
    let task = tokio::spawn(app.oneshot(request));
    entered.notified().await;
    token.cancel();
    assert_eq!(
        task.await.unwrap().unwrap().status(),
        StatusCode::REQUEST_TIMEOUT
    );
    assert_eq!(dropped.load(std::sync::atomic::Ordering::SeqCst), 1);
}
#[tokio::test]
async fn multiple_binary_files_repeated_fields_binding_and_readers_are_owned_and_cached() {
    #[derive(Deserialize)]
    struct Fields {
        title: Vec<String>,
    }
    let app = Nancy::new("/").post_async("/", |ctx: Context<'static>| async move {
        let data = ctx.multipart().await?;
        let again = ctx.multipart().await?;
        assert!(Arc::ptr_eq(&data, &again));
        let model: Fields = ctx.bind()?;
        assert_eq!(model.title, ["Nancy", "Rust"]);
        assert_eq!(data.files.len(), 2);
        assert_eq!(
            data.files[0].content_type.as_deref(),
            Some("application/octet-stream")
        );
        assert_eq!(data.files[0].field, "upload");
        let mut read = Vec::new();
        data.files[0].reader().read_to_end(&mut read).unwrap();
        assert_eq!(read, [0, 255, 1]);
        assert_eq!(data.files[1].bytes(), "hello");
        Ok::<_, BindingError>("ok")
    });
    Browser::new(app)
        .request(Method::POST, "/?title=query")
        .header("content-type", "multipart/form-data; boundary=\"BOUNDARY\"")
        .body(body(&[
            ("title", None, b"Nancy"),
            ("title", None, b"Rust"),
            ("upload", Some("a.bin"), &[0, 255, 1]),
            ("upload", Some("b.txt"), b"hello"),
        ]))
        .send()
        .await
        .unwrap()
        .assert_body("ok");
}
#[tokio::test]
async fn filenames_are_metadata_and_safe_path_never_uses_client_directories() {
    for original in [
        "../../secret.txt",
        "C:\\fakepath\\secret.txt",
        "/etc/passwd",
        "..",
        ".",
        "CON",
        "a:b.txt",
    ] {
        let app = Nancy::new("/").post_async("/", |ctx: Context<'static>| async move {
            let data = ctx.multipart().await?;
            let file = &data.files[0];
            let path = file.safe_path("/tmp/uploads");
            assert_eq!(path.parent().unwrap(), std::path::Path::new("/tmp/uploads"));
            assert_eq!(path.file_name().unwrap(), file.filename());
            assert!(file.filename().starts_with("upload-"));
            assert!(!file.filename().contains(['/', '\\', ':']));
            Ok::<_, BindingError>("safe")
        });
        Browser::new(app)
            .request(Method::POST, "/")
            .header("content-type", MEDIA)
            .body(body(&[("upload", Some(original), b"file")]))
            .send()
            .await
            .unwrap()
            .assert_body("safe");
    }
}
#[tokio::test]
async fn missing_invalid_boundaries_and_truncated_parts_are_safe_errors_before_handler() {
    let app = Nancy::new("/").post("/", || "handler");
    let browser = Browser::new(app);
    for media in [
        "multipart/form-data",
        "multipart/form-data; boundary=\"\"",
        "multipart/form-data; boundary=bad@boundary",
    ] {
        browser
            .request(Method::POST, "/")
            .header("content-type", media)
            .body("secret")
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::BAD_REQUEST);
    }
    for bytes in [
        b"--BOUNDARY\r\nContent-Disposition: form-data; name=\"x\"\r\n\r\nsecret".to_vec(),
        b"--BOUNDARY\r\nContent-Disposition: form-data\r\n\r\nsecret\r\n--BOUNDARY--\r\n".to_vec(),
        body(&[("field", None, &[255])]),
    ] {
        let result = browser
            .request(Method::POST, "/")
            .header("content-type", MEDIA)
            .body(bytes)
            .send()
            .await
            .unwrap();
        result.assert_status(StatusCode::BAD_REQUEST);
        assert!(!result.text().unwrap().contains("secret"));
    }
}
#[tokio::test]
async fn aggregate_part_count_file_and_text_limits_include_exact_boundaries() {
    let data = body(&[("upload", Some("a.txt"), b"1234"), ("name", None, b"1234")]);
    let base = MultipartConfiguration {
        max_body_bytes: data.len(),
        max_parts: 2,
        max_file_bytes: 4,
        max_field_bytes: 4,
    };
    for (config, status) in [
        (base.clone(), StatusCode::OK),
        (
            MultipartConfiguration {
                max_body_bytes: data.len() - 1,
                ..base.clone()
            },
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
        (
            MultipartConfiguration {
                max_parts: 1,
                ..base.clone()
            },
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
        (
            MultipartConfiguration {
                max_file_bytes: 3,
                ..base.clone()
            },
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
        (
            MultipartConfiguration {
                max_field_bytes: 3,
                ..base
            },
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let env = Environment::builder().set(config).unwrap().build().unwrap();
        let app = Nancy::new("/").environment(env).unwrap().post("/", || "ok");
        Browser::new(app)
            .request(Method::POST, "/")
            .header("content-type", MEDIA)
            .body(data.clone())
            .send()
            .await
            .unwrap()
            .assert_status(status);
    }
    assert!(
        Environment::builder()
            .set(MultipartConfiguration {
                max_parts: 0,
                ..Default::default()
            })
            .unwrap()
            .build()
            .is_err()
    );
}
#[tokio::test]
async fn cancelling_a_handler_releases_parsed_upload_buffers_without_temp_files() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let signal = entered.clone();
    let saved = Arc::new(Mutex::new(Weak::<MultipartData>::new()));
    let captured = saved.clone();
    let app = Nancy::new("/").post_async("/", move |ctx: Context<'static>| {
        let signal = signal.clone();
        let captured = captured.clone();
        async move {
            let data = ctx.multipart().await.unwrap();
            *captured.lock().unwrap() = Arc::downgrade(&data);
            signal.notify_one();
            std::future::pending::<String>().await
        }
    });
    let task = tokio::spawn(
        app.oneshot(
            Request::builder()
                .method(Method::POST)
                .header("content-type", MEDIA)
                .body(Bytes::from(body(&[("upload", Some("a.txt"), b"payload")])))
                .unwrap(),
        ),
    );
    entered.notified().await;
    assert!(saved.lock().unwrap().upgrade().is_some());
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(saved.lock().unwrap().upgrade().is_none());
}
#[tokio::test]
async fn native_chunked_nonseekable_uploads_preserve_boundaries_split_across_frames() {
    let app = Nancy::new("/").post_async("/", |ctx: Context<'static>| async move {
        ctx.multipart()
            .await
            .map(|data| data.files[0].bytes().clone())
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(nancyrx::serve(listener, app));
    let result=tokio::task::spawn_blocking(move || {
        let mut stream=std::net::TcpStream::connect_timeout(&address,Duration::from_secs(5)).unwrap();stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(format!("POST / HTTP/1.1\r\nHost: localhost\r\nContent-Type: {MEDIA}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        for chunk in body(&[("upload",Some("a.txt"),b"native")]).chunks(7) {stream.write_all(format!("{:x}\r\n",chunk.len()).as_bytes()).unwrap();stream.write_all(chunk).unwrap();stream.write_all(b"\r\n").unwrap();}
        stream.write_all(b"0\r\n\r\n").unwrap();let mut response=String::new();stream.read_to_string(&mut response).unwrap();assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));assert!(response.ends_with("native"));
    }).await;
    server.abort();
    let _ = server.await;
    result.unwrap();
}
