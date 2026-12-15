mod methods {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/support/greetings.rs"
    ));
}

mod macros {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/support/macro_greetings.rs"
    ));
}

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use http_body_util::BodyExt;
use hyper::Request;
use nancyrx::{Nancy, Response, StatusCode, nancy};
use tower::ServiceExt;

async fn snapshot(response: Response) -> (StatusCode, hyper::HeaderMap, hyper::body::Bytes) {
    let (parts, body) = response.into_parts();
    (
        parts.status,
        parts.headers,
        body.collect().await.unwrap().to_bytes(),
    )
}

#[tokio::test]
async fn macro_and_method_hello_world_have_identical_responses() {
    let methods = Nancy::new("/").get("/", || "Hello, world!\n");
    let macros = nancy! { "/" { get "/" => "Hello, world!\n"; } };
    for (method, path) in [("GET", "/"), ("GET", "/missing"), ("POST", "/")] {
        let request = || {
            Request::builder()
                .method(method)
                .uri(path)
                .body(())
                .unwrap()
        };
        let expected = snapshot(methods.clone().oneshot(request()).await.unwrap()).await;
        let actual = snapshot(macros.clone().oneshot(request()).await.unwrap()).await;
        assert_eq!(actual, expected);
    }
}

#[tokio::test]
async fn both_actual_greeting_examples_share_the_same_behavior() {
    let expected_visits = Arc::new(AtomicUsize::new(0));
    let actual_visits = Arc::new(AtomicUsize::new(0));
    let methods = methods::application(Arc::clone(&expected_visits));
    let macros = macros::application(Arc::clone(&actual_visits));
    for (path, key) in [
        ("/greetings/hello/Nancy", None),
        ("/greetings/hello/Nancy", Some("wrong")),
        ("/stats/", None),
        ("/greetings/hello/Nancy", Some("nancy")),
        ("/greetings/hello/Rust%20User", Some("nancy")),
        ("/greetings/hello/%FF", Some("nancy")),
        ("/stats/", None),
        ("/missing", None),
    ] {
        let request = || {
            let mut request = Request::builder().uri(path);
            if let Some(key) = key {
                request = request.header("x-demo-key", key);
            }
            request.body(()).unwrap()
        };
        let expected = snapshot(methods.clone().oneshot(request()).await.unwrap()).await;
        let actual = snapshot(macros.clone().oneshot(request()).await.unwrap()).await;
        assert_eq!(actual, expected, "different behavior for {path}");
        assert_eq!(
            actual_visits.load(Ordering::Relaxed),
            expected_visits.load(Ordering::Relaxed)
        );
    }
    assert_eq!(actual_visits.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn response_bodies_are_lazy_and_captured_state_outlives_construction() {
    fn app(calls: Arc<AtomicUsize>) -> Nancy {
        nancy! {
            "/" {
                get "/" => {
                    format!("Visit {}", calls.fetch_add(1, Ordering::SeqCst) + 1)
                };
            }
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let app = app(Arc::clone(&calls));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    for expected in ["Visit 1", "Visit 2"] {
        let (_, _, body) = snapshot(app.clone().oneshot(Request::new(())).await.unwrap()).await;
        assert_eq!(body, expected);
    }
}

#[tokio::test]
async fn generated_types_do_not_depend_on_imports_or_caller_type_names() {
    struct Context;
    struct Nancy;
    let _shadows = (Context, Nancy);
    let app = nancyrx::nancy! {
        "/hello" {
            get "/{name}" => |request| request.params["name"].clone();
        }
    };
    let request = Request::builder().uri("/hello/Nancy").body(()).unwrap();
    let (_, _, body) = snapshot(app.oneshot(request).await.unwrap()).await;
    assert_eq!(body, "Nancy");
}

#[tokio::test]
async fn includes_are_evaluated_once_and_both_apis_can_be_mixed() {
    let registrations = AtomicUsize::new(0);
    let app = nancy! {
        "/" {
            include {
                registrations.fetch_add(1, Ordering::SeqCst);
                Nancy::new("/health").get("/ready", || "Ready")
            };
            get "/" => "Home";
        }
    }
    .get("/extra", || "Extra");
    assert_eq!(registrations.load(Ordering::SeqCst), 1);
    for (path, expected) in [
        ("/health/ready", "Ready"),
        ("/", "Home"),
        ("/extra", "Extra"),
    ] {
        let request = Request::builder().uri(path).body(()).unwrap();
        let (_, _, body) = snapshot(app.clone().oneshot(request).await.unwrap()).await;
        assert_eq!(body, expected);
    }
    assert_eq!(registrations.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn macro_hooks_keep_order_and_module_scope_after_composition() {
    fn guarded_handler() -> &'static str {
        panic!("Guarded handler must not run")
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let first = Arc::clone(&calls);
    let second = Arc::clone(&calls);
    let guarded = nancy! {
        "/private" {
            get "/" => guarded_handler();
            before => |ctx| {
                assert_eq!(ctx.path(), "/private/");
                assert_eq!(first.fetch_add(1, Ordering::SeqCst), 0);
                None::<StatusCode>
            };
            before => |_ctx| {
                assert_eq!(second.fetch_add(1, Ordering::SeqCst), 1);
                Some(StatusCode::FORBIDDEN)
            };
        }
    };
    let app = nancy! {
        "/" {
            include guarded;
            get "/" => "Public";
        }
    };
    let request = Request::builder().uri("/private/").body(()).unwrap();
    assert_eq!(
        app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let (_, _, body) = snapshot(app.oneshot(Request::new(())).await.unwrap()).await;
    assert_eq!(body, "Public");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn macro_can_produce_an_empty_module_or_a_status_response() {
    let empty = nancy! { "/" {} };
    assert_eq!(
        empty.oneshot(Request::new(())).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    let app = nancy! { "/" { get "/" => StatusCode::ACCEPTED; } };
    assert_eq!(
        app.oneshot(Request::new(())).await.unwrap().status(),
        StatusCode::ACCEPTED
    );
}

#[test]
#[should_panic(expected = "duplicate GET route")]
fn macro_uses_the_same_route_validation_as_the_methods() {
    nancy! { "/" { get "/" => "First"; get "/" => "Second"; } };
}
