use http_body_util::BodyExt;
use hyper::header::{ALLOW, CONTENT_TYPE};
use hyper::{Request, StatusCode};
use nancyrx::Nancy;
use tower::ServiceExt;

#[tokio::test]
async fn root_returns_hello_world_through_tower() {
    let app = Nancy::new("/").get("/", || "Hello, world!\n");
    let response = app.oneshot(Request::new(())).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body, "Hello, world!\n");
}

#[tokio::test]
async fn unknown_path_returns_not_found() {
    let app = Nancy::new("/").get("/", || "Hello, world!\n");
    let request = Request::builder().uri("/missing").body(()).unwrap();
    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn unsupported_method_advertises_get() {
    let app = Nancy::new("/").get("/", || "Hello, world!\n");
    let request = Request::builder().method("POST").uri("/").body(()).unwrap();
    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()[ALLOW], "GET");
}
