mod example {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/support/greetings.rs"
    ));
}

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use http_body_util::BodyExt;
use hyper::Request;
use nancyrx::{Context, Nancy, Response, StatusCode};
use tower::ServiceExt;

async fn body(response: Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn request(path: &str, key: Option<&str>) -> Request<()> {
    let mut request = Request::builder().uri(path);
    if let Some(key) = key {
        request = request.header("x-demo-key", key);
    }
    request.body(()).unwrap()
}

#[tokio::test]
async fn example_shares_state_and_keeps_its_guard_scoped_to_greetings() {
    let visits = Arc::new(AtomicUsize::new(0));
    let app = example::application(Arc::clone(&visits));

    for key in [None, Some("wrong")] {
        let response = app
            .clone()
            .oneshot(request("/greetings/hello/Nancy", key))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(
            response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .is_empty()
        );
    }
    assert_eq!(visits.load(Ordering::Relaxed), 0);

    for (name, expected) in [
        ("Nancy", "Hello, Nancy! Visit 1.\n"),
        ("Rust", "Hello, Rust! Visit 2.\n"),
    ] {
        let path = format!("/greetings/hello/{name}");
        let response = app
            .clone()
            .oneshot(request(&path, Some("nancy")))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body(response).await, expected);
    }

    assert_eq!(
        body(app.clone().oneshot(request("/stats/", None)).await.unwrap()).await,
        "Visits: 2\n"
    );
    assert_eq!(
        body(app.oneshot(request("/", None)).await.unwrap()).await,
        "Hello, world!\n"
    );
}

#[tokio::test]
async fn parameters_are_decoded_once_after_route_matching() {
    let app = Nancy::new("/hello").get("/{name}", |ctx: &Context| ctx.params["name"].clone());
    for (path, expected) in [
        ("/hello/Nancy%20Rust", "Nancy Rust"),
        ("/hello/%E2%9C%93", "✓"),
        ("/hello/a%2Fb", "a/b"),
        ("/hello/a%252Fb", "a%2Fb"),
        ("/hello/a+b", "a+b"),
        ("/hello/Rust?name=Other", "Rust"),
    ] {
        assert_eq!(
            body(app.clone().oneshot(request(path, None)).await.unwrap()).await,
            expected
        );
    }
}

#[tokio::test]
async fn invalid_parameter_encoding_is_rejected_before_hooks_and_handlers() {
    let app = Nancy::new("/hello")
        .before(|_| -> Option<StatusCode> { panic!("Invalid captures must not reach hooks") })
        .get("/{name}", || -> &'static str {
            panic!("Invalid captures must not reach handlers")
        });
    for path in ["/hello/%", "/hello/%2", "/hello/%GG", "/hello/%FF"] {
        let response = app.clone().oneshot(request(path, None)).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn literal_routes_win_and_parameters_never_leak_between_requests() {
    let app = Nancy::new("/")
        .get("/users/{id}/posts/{post}", |ctx: &Context| {
            format!("{}:{}", ctx.params["id"], ctx.params["post"])
        })
        .get("/users/new/posts/latest", || "Literal");
    for (path, expected) in [
        ("/users/42/posts/7", "42:7"),
        ("/users/new/posts/latest", "Literal"),
        ("/users/99/posts/1", "99:1"),
    ] {
        assert_eq!(
            body(app.clone().oneshot(request(path, None)).await.unwrap()).await,
            expected
        );
    }
    for path in [
        "/users//posts/7",
        "/users/42/posts/",
        "/users/42/posts/7/extra",
    ] {
        assert_eq!(
            app.clone()
                .oneshot(request(path, None))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn hooks_are_ordered_short_circuit_and_apply_to_routes_declared_before_them() {
    let calls = Arc::new(AtomicUsize::new(0));
    let first = Arc::clone(&calls);
    let second = Arc::clone(&calls);
    let app = Nancy::new("/")
        .get("/", || -> &'static str {
            panic!("Short-circuited handler must not run")
        })
        .before(move |_| {
            assert_eq!(first.fetch_add(1, Ordering::SeqCst), 0);
            None::<StatusCode>
        })
        .before(move |_| {
            assert_eq!(second.fetch_add(1, Ordering::SeqCst), 1);
            Some(StatusCode::FORBIDDEN)
        })
        .before(|_| -> Option<StatusCode> { panic!("Later hooks must not run") });
    assert_eq!(
        app.oneshot(request("/", None)).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn root_module_hooks_do_not_leak_into_independently_included_modules() {
    let app = Nancy::new("/")
        .get("/private", || "Private")
        .include(Nancy::new("/public").get("/", || "Public"))
        .before(|_| Some(StatusCode::FORBIDDEN));
    assert_eq!(
        app.clone()
            .oneshot(request("/private", None))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        body(app.oneshot(request("/public/", None)).await.unwrap()).await,
        "Public"
    );
}

#[tokio::test]
async fn hooks_added_to_a_clone_do_not_change_the_original_module() {
    let original = Nancy::new("/").get("/", || "Open");
    let guarded = original.clone().before(|_| Some(StatusCode::FORBIDDEN));
    assert_eq!(
        original.oneshot(request("/", None)).await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        guarded.oneshot(request("/", None)).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn routing_errors_do_not_execute_module_hooks() {
    let app = Nancy::new("/")
        .before(|_| -> Option<StatusCode> { panic!("Routing errors must not reach module hooks") })
        .get("/hello/{name}", || "Hello");
    assert_eq!(
        app.clone()
            .oneshot(request("/missing", None))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    let post = Request::builder()
        .method("POST")
        .uri("/hello/Nancy")
        .body(())
        .unwrap();
    assert_eq!(
        app.oneshot(post).await.unwrap().status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
}

#[tokio::test]
async fn contexts_expose_metadata_and_allow_a_custom_short_circuit_response() {
    let app = Nancy::new("/hello")
        .before(|ctx| {
            assert_eq!(ctx.method(), hyper::Method::GET);
            assert_eq!(ctx.path(), "/hello/Nancy");
            assert_eq!(ctx.param("name"), Some("Nancy"));
            assert_eq!(ctx.param("missing"), None);
            Some(
                hyper::Response::builder()
                    .status(429)
                    .header("retry-after", "1")
                    .body(nancyrx::Body::new(hyper::body::Bytes::new()))
                    .unwrap(),
            )
        })
        .get("/{name}", || "Unreachable");
    let response = app.oneshot(request("/hello/Nancy", None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.headers()["retry-after"], "1");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shared_state_is_safe_across_concurrent_service_clones() {
    let visits = Arc::new(AtomicUsize::new(0));
    let app = example::application(Arc::clone(&visits));
    let mut tasks = Vec::new();
    for index in 0..32 {
        let app = app.clone();
        tasks.push(tokio::spawn(async move {
            let response = app
                .oneshot(request(&format!("/greetings/hello/{index}"), Some("nancy")))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert!(
                body(response)
                    .await
                    .starts_with(&format!("Hello, {index}! Visit "))
            );
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(visits.load(Ordering::Relaxed), 32);
}

#[test]
#[should_panic(expected = "invalid or conflicting GET route")]
fn ambiguous_parameter_patterns_fail_during_registration() {
    Nancy::new("/")
        .get("/{name}", || "First")
        .get("/{other}", || "Second");
}

#[test]
#[should_panic(expected = "invalid or conflicting GET route")]
fn malformed_parameter_patterns_fail_during_registration() {
    Nancy::new("/").get("/{name", || "Invalid");
}
