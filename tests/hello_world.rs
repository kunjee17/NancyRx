use http_body_util::BodyExt;
use hyper::header::{ALLOW, CONTENT_TYPE};
use hyper::{Request, StatusCode};
use nancyrx::hello_world;
use tower::{Service, service_fn};

#[tokio::test]
async fn root_returns_hello_world_through_tower() {
    let mut app = service_fn(hello_world);
    let response = app.call(Request::new(())).await.unwrap();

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
    let mut app = service_fn(hello_world);
    let request = Request::builder().uri("/missing").body(()).unwrap();
    let response = app.call(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn unsupported_method_advertises_get() {
    let mut app = service_fn(hello_world);
    let request = Request::builder().method("POST").uri("/").body(()).unwrap();
    let response = app.call(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()[ALLOW], "GET");
}
