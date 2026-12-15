use nancyrx::{Browser, Cleanup, Context, LifecycleError, Nancy, StatusCode};
use std::sync::{Arc, Mutex};
fn record(events: &Arc<Mutex<Vec<&'static str>>>, name: &'static str) {
    events.lock().unwrap().push(name);
}
#[tokio::test]
async fn lifecycle_orders_phases_once_and_cleans_after_last_clone_and_request() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let h = events.clone();
    let i = events.clone();
    let s = events.clone();
    let r = events.clone();
    let e = events.clone();
    let app = Nancy::new("/")
        .get("/", move |ctx: &Context| {
            record(&h, "handler");
            assert_eq!(ctx.extension::<u32>(), Some(42));
            "ok"
        })
        .bootstrap()
        .initialize(move |_| {
            record(&i, "initialize");
            Ok(Cleanup::new(move || record(&i, "dispose-initialize")))
        })
        .startup(move |_| {
            record(&s, "startup");
            Ok(Cleanup::new(move || record(&s, "dispose-startup")))
        })
        .request_start(move |info| {
            record(&r, "request-start");
            info.insert(42u32);
            Ok(())
        })
        .request_end(move |info| {
            assert_eq!(info.extension::<u32>(), Some(42));
            record(&e, "request-end");
            Ok(())
        })
        .build()
        .unwrap();
    let clone = app.clone();
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
    assert_eq!(
        *events.lock().unwrap(),
        [
            "initialize",
            "startup",
            "request-start",
            "handler",
            "request-end"
        ]
    );
    drop(clone);
    assert_eq!(
        *events.lock().unwrap(),
        [
            "initialize",
            "startup",
            "request-start",
            "handler",
            "request-end",
            "dispose-startup",
            "dispose-initialize"
        ]
    );
}
#[test]
fn partial_initialization_and_startup_failure_dispose_completed_steps_in_reverse() {
    for startup_failure in [false, true] {
        let events = Arc::new(Mutex::new(Vec::new()));
        let a = events.clone();
        let b = events.clone();
        let builder = Nancy::new("/")
            .bootstrap()
            .initialize(move |_| Ok(Cleanup::new(move || record(&a, "first"))));
        let builder = if startup_failure {
            builder
                .startup(move |_| Ok(Cleanup::new(move || record(&b, "second"))))
                .startup(|_| Err(LifecycleError("failed".into())))
        } else {
            builder
                .initialize(move |_| Ok(Cleanup::new(move || record(&b, "second"))))
                .initialize(|_| Err(LifecycleError("failed".into())))
        };
        assert!(builder.build().is_err());
        assert_eq!(*events.lock().unwrap(), ["second", "first"]);
    }
}

#[test]
fn outstanding_or_cancelled_request_future_holds_application_resources_until_teardown() {
    use tower::Service;
    let events = Arc::new(Mutex::new(Vec::new()));
    let cleanup = events.clone();
    let end = events.clone();
    let mut app = Nancy::new("/")
        .get("/", || "ok")
        .bootstrap()
        .startup(move |_| Ok(Cleanup::new(move || record(&cleanup, "shutdown"))))
        .request_end(move |_| {
            record(&end, "end");
            Ok(())
        })
        .build()
        .unwrap();
    let future = app.call(http::Request::new(()));
    drop(app);
    assert!(events.lock().unwrap().is_empty());
    drop(future);
    assert_eq!(*events.lock().unwrap(), ["end", "shutdown"]);
}

#[tokio::test]
async fn initialization_can_override_registration_before_startup_and_teardown_errors_do_not_recurse()
 {
    let app = Nancy::new("/")
        .get("/", || "home")
        .bootstrap()
        .initialize(|app| {
            *app = app.clone().get("/extra", || "extra");
            Ok(Cleanup::default())
        })
        .startup(|app| {
            assert_eq!(app.routes().len(), 2);
            Ok(Cleanup::default())
        })
        .request_end(|_| Err(LifecycleError("private teardown details".into())))
        .build()
        .unwrap();
    Browser::new(app)
        .get("/extra")
        .send()
        .await
        .unwrap()
        .assert_body("extra");
}
#[tokio::test]
async fn startup_and_teardown_cover_missing_routes_and_start_failure_without_dispatch() {
    let ends = Arc::new(Mutex::new(0));
    let end = ends.clone();
    let app = Nancy::new("/")
        .get("/", || -> &'static str {
            panic!("failed startup reached handler")
        })
        .bootstrap()
        .request_start(|info| {
            if info.headers.contains_key("x-fail") {
                Err(LifecycleError("private".into()))
            } else {
                Ok(())
            }
        })
        .request_end(move |_| {
            *end.lock().unwrap() += 1;
            Ok(())
        })
        .build()
        .unwrap();
    let browser = Browser::new(app);
    browser
        .get("/missing")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    browser
        .get("/")
        .header("x-fail", "yes")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
    assert_eq!(*ends.lock().unwrap(), 2);
}
