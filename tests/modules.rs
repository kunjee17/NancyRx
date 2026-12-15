use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use http_body_util::BodyExt;
use hyper::header::{ALLOW, CONTENT_TYPE};
use hyper::{Request, StatusCode};
use nancyrx::{Nancy, Response};
use tower::{ServiceBuilder, ServiceExt};

async fn body(response: Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn independently_defined_modules_keep_their_prefixes() {
    fn greetings() -> Nancy {
        Nancy::new("/greetings").get("/hello", || "Hello!")
    }

    let app = Nancy::new("/")
        .get("/", || "Home")
        .include(greetings())
        .include(Nancy::new("/health").get("/ready", || "Ready"));

    for (path, expected) in [
        ("/", "Home"),
        ("/greetings/hello", "Hello!"),
        ("/health/ready", "Ready"),
    ] {
        let request = Request::builder().uri(path).body(()).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body(response).await, expected);
    }
}

#[tokio::test]
async fn included_modules_are_not_rebased_to_the_receiving_module() {
    let app = Nancy::new("/parent")
        .get("/home", || "Parent")
        .include(Nancy::new("/child").get("/home", || "Child"));
    let request = Request::builder().uri("/child/home").body(()).unwrap();
    assert_eq!(body(app.oneshot(request).await.unwrap()).await, "Child");
}

#[tokio::test]
async fn prefix_separator_and_trailing_slash_behavior_is_explicit() {
    let app = Nancy::new("/api/")
        .routing_config(nancyrx::RouteConfiguration::strict())
        .get("/", || "Index")
        .get("/hello", || "Hello");

    for (path, status) in [
        ("/api/", StatusCode::OK),
        ("/api/hello", StatusCode::OK),
        ("/api", StatusCode::NOT_FOUND),
        ("/api/hello/", StatusCode::NOT_FOUND),
        ("/api//hello", StatusCode::NOT_FOUND),
    ] {
        let request = Request::builder().uri(path).body(()).unwrap();
        assert_eq!(app.clone().oneshot(request).await.unwrap().status(), status);
    }
}

#[tokio::test]
async fn queries_do_not_change_literal_route_matching() {
    let app = Nancy::new("/").get("/hello", || "Hello");
    let request = Request::builder()
        .uri("/hello?name=Nancy")
        .body(())
        .unwrap();
    assert_eq!(body(app.oneshot(request).await.unwrap()).await, "Hello");
}

#[tokio::test]
async fn owned_responses_and_captured_state_work_without_registration_time_calls() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let app = Nancy::new("/").get("/", move || {
        format!("Visit {}", counter.fetch_add(1, Ordering::SeqCst) + 1)
    });

    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        body(app.clone().oneshot(Request::new(())).await.unwrap()).await,
        "Visit 1"
    );
    assert_eq!(
        body(app.oneshot(Request::new(())).await.unwrap()).await,
        "Visit 2"
    );
}

#[tokio::test]
async fn rejected_requests_do_not_invoke_handlers() {
    let app = Nancy::new("/").get("/", || -> &'static str {
        panic!("A rejected request must not reach this handler")
    });
    let request = Request::builder().method("POST").uri("/").body(()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()[ALLOW], "GET");
    assert_eq!(body(response).await, "Method not allowed\n");

    let request = Request::builder().uri("/missing").body(()).unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(body(response).await, "Not found\n");
}

#[tokio::test]
async fn an_empty_module_returns_not_found() {
    let response = Nancy::new("/").oneshot(Request::new(())).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn explicit_responses_keep_their_status_and_headers() {
    let app = Nancy::new("/").get("/", || {
        hyper::Response::builder()
            .status(StatusCode::ACCEPTED)
            .header("x-example", "nancy")
            .body(http_body_util::Full::new(hyper::body::Bytes::from_static(
                b"Queued",
            )))
            .unwrap()
    });
    let response = app.oneshot(Request::new(())).await.unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(response.headers()["x-example"], "nancy");
    assert_eq!(body(response).await, "Queued");
}

#[tokio::test]
async fn standard_tower_middleware_composes_with_modules() {
    let app = ServiceBuilder::new()
        .map_response(|mut response: Response| {
            response
                .headers_mut()
                .insert("x-middleware", "tower".parse().unwrap());
            response
        })
        .service(Nancy::new("/").get("/", || "Hello"));
    let response = app.oneshot(Request::new(())).await.unwrap();
    assert_eq!(response.headers()["x-middleware"], "tower");
    assert_eq!(
        response.headers()[CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );
    assert_eq!(body(response).await, "Hello");
}

#[tokio::test]
async fn adding_routes_to_a_clone_does_not_change_the_original() {
    let original = Nancy::new("/").get("/", || "Original");
    let extended = original.clone().get("/extra", || "Extra");
    let request = || Request::builder().uri("/extra").body(()).unwrap();
    assert_eq!(
        original.oneshot(request()).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        body(extended.oneshot(request()).await.unwrap()).await,
        "Extra"
    );
}

#[test]
#[should_panic(expected = "duplicate GET route")]
fn duplicate_routes_fail_at_registration() {
    Nancy::new("/").get("/", || "First").get("/", || "Second");
}

#[test]
#[should_panic(expected = "duplicate GET route")]
fn conflicting_included_modules_fail_at_registration() {
    Nancy::new("/")
        .get("/hello", || "First")
        .include(Nancy::new("/").get("/hello", || "Second"));
}

#[test]
fn malformed_prefixes_and_paths_fail_at_registration() {
    for path in ["", "relative", "/hello?query=1", "/hello#fragment"] {
        assert!(std::panic::catch_unwind(|| Nancy::new(path)).is_err());
        assert!(std::panic::catch_unwind(|| Nancy::new("/").get(path, || "Hello")).is_err());
    }
}
