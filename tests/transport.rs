use hyper::{
    Request,
    body::{Body, Bytes, Frame, SizeHint},
};
use nancyrx::{Context, Environment, HttpBody, Nancy, StatusCode, TransportConfiguration, serve};
use std::{
    io::{Read, Write},
    pin::Pin,
    task::{Context as TaskContext, Poll},
    time::Duration,
};
use tower::ServiceExt;
struct Broken;
impl Body for Broken {
    type Data = Bytes;
    type Error = std::io::Error;
    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut TaskContext<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        Poll::Ready(Some(Err(std::io::Error::other("private transport error"))))
    }
    fn size_hint(&self) -> SizeHint {
        SizeHint::default()
    }
}
#[tokio::test]
async fn stream_errors_are_safe_bad_requests() {
    let app = Nancy::new("/").get("/", || "must not execute");
    let response = app.oneshot(Request::new(HttpBody(Broken))).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(
        http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes()
            .is_empty()
    );
}
#[tokio::test]
async fn native_chunked_payloads_reach_handlers_and_enforce_aggregate_limit() {
    let env = Environment::builder()
        .set(TransportConfiguration { max_body_bytes: 4 })
        .unwrap()
        .build()
        .unwrap();
    let app = Nancy::new("/")
        .post("/", |ctx: &Context| ctx.body().clone())
        .environment(env)
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve(listener, app));
    let result=tokio::task::spawn_blocking(move || {
        for (payload,status) in [("2\r\nab\r\n2\r\ncd\r\n0\r\n\r\n","200 OK"),("3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n","413 Payload Too Large")] {
            let mut stream=std::net::TcpStream::connect_timeout(&address,Duration::from_secs(5)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            stream.write_all(format!("POST / HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{payload}").as_bytes()).unwrap();
            let mut response=String::new();stream.read_to_string(&mut response).unwrap();
            assert!(response.starts_with(&format!("HTTP/1.1 {status}\r\n")),"{response}");
            if status=="200 OK" { assert!(response.ends_with("abcd")); }
        }
    }).await;
    server.abort();
    let _ = server.await;
    result.unwrap();
}
