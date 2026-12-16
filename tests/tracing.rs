use nancyrx::{
    Browser, Context, Nancy, Pipeline, RequestError, RequestTracing, StatusCode, TraceOutcome,
    TracePhase,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn tracing_is_lazy_when_disabled_and_records_ordered_safe_route_metadata_when_enabled() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let store = RequestTracing::new(4).unwrap();
    store.set_enabled(false);
    let app = Nancy::new("/users")
        .tracing(store.clone())
        .get("/{id}", move |ctx: &Context| {
            let count = count.clone();
            ctx.trace(|| {
                count.fetch_add(1, Ordering::SeqCst);
                "cache.hit"
            });
            ctx.trace_id()
                .map(|id| id.to_string())
                .unwrap_or_else(|| "disabled".into())
        })
        .route_name("user");
    let browser = Browser::new(app);
    browser
        .get("/users/private-id?token=private-query")
        .header("authorization", "Bearer credential")
        .header("cookie", "secret=cookie-value")
        .header("x-request-id", "spoofed")
        .send()
        .await
        .unwrap()
        .assert_body("disabled");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(store.records().is_empty());
    store.set_enabled(true);
    let response = browser
        .get("/users/private-id?token=private-query")
        .header("authorization", "Bearer credential")
        .header("cookie", "secret=cookie-value")
        .header("x-request-id", "spoofed")
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.headers["x-request-id"].to_str().unwrap(),
        response.text().unwrap()
    );
    let records = store.records();
    assert_eq!(records.len(), 1);
    let trace = &records[0];
    assert_eq!(trace.route.as_deref(), Some("/users/{id}"));
    assert_eq!(trace.route_name.as_deref(), Some("user"));
    assert_eq!(trace.status, Some(200));
    assert_eq!(trace.outcome, TraceOutcome::Completed);
    let phases: Vec<_> = trace.events.iter().map(|e| e.phase).collect();
    assert_eq!(
        phases,
        [
            TracePhase::Started,
            TracePhase::BodyRead,
            TracePhase::Before,
            TracePhase::RouteMatched,
            TracePhase::ModuleBefore,
            TracePhase::HandlerStarted,
            TracePhase::Checkpoint,
            TracePhase::HandlerFinished,
            TracePhase::After,
            TracePhase::After,
            TracePhase::ResponseReady,
            TracePhase::Completed
        ]
    );
    assert!(
        trace
            .events
            .windows(2)
            .all(|pair| pair[0].elapsed_micros <= pair[1].elapsed_micros)
    );
    let serialized = serde_json::to_string(&records).unwrap();
    for secret in [
        "private-id",
        "private-query",
        "credential",
        "cookie-value",
        "spoofed",
    ] {
        assert!(!serialized.contains(secret), "{secret}");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn errors_and_cancellation_have_correlation_without_capturing_error_messages() {
    let store = RequestTracing::new(8).unwrap();
    let app = Nancy::new("/")
        .tracing(store.clone())
        .get("/error", || {
            Err::<String, _>(RequestError::new(
                nancyrx::ErrorStage::Handler,
                "secret-error-value",
            ))
        })
        .get_async("/pending", || async {
            std::future::pending::<String>().await
        });
    Browser::new(app.clone())
        .get("/error")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR);
    let trace = &store.records()[0];
    assert!(
        trace
            .events
            .iter()
            .any(|event| event.phase == TracePhase::Error)
    );
    assert!(
        !serde_json::to_string(trace)
            .unwrap()
            .contains("secret-error-value")
    );
    use tower::Service;
    let mut app = app;
    let request = http::Request::builder()
        .uri("/pending")
        .body(hyper::body::Bytes::new())
        .unwrap();
    let future = app.call(request);
    drop(future);
    assert_eq!(
        store.records().last().unwrap().outcome,
        TraceOutcome::Cancelled
    );
}

#[tokio::test]
async fn stores_and_events_are_bounded_under_parallel_requests_and_callbacks_are_isolated() {
    let store = RequestTracing::new(3)
        .unwrap()
        .observer(|_| panic!("observer failure"))
        .unwrap();
    let app = Nancy::new("/")
        .tracing(store.clone())
        .get("/{id}", |ctx: &Context| {
            for _ in 0..100 {
                ctx.trace(|| "bounded.label");
            }
            ctx.trace(|| "not a payload log = secret");
            ctx.trace(|| -> &'static str { panic!("checkpoint failure") });
            "ok"
        });
    let browser = Browser::new(app);
    let requests = (0..12).map(|id| browser.get(&format!("/{id}")).send());
    for response in futures_util::future::join_all(requests).await {
        response.unwrap().assert_body("ok");
    }
    let records = store.records();
    assert_eq!(records.len(), 3);
    let ids: std::collections::HashSet<_> = records.iter().map(|record| record.id).collect();
    assert_eq!(ids.len(), 3);
    assert!(
        records
            .iter()
            .all(|record| record.events.len() == 32 && record.dropped_events > 0)
    );
    store.clear();
    assert!(store.records().is_empty());
    assert!(RequestTracing::new(0).is_err());
    assert!(RequestTracing::new(1025).is_err());
    assert!(store.clone().observer(|_| {}).is_err());
}

#[tokio::test]
async fn streaming_completion_body_errors_and_disconnects_finish_the_owned_trace() {
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let store = RequestTracing::new(4).unwrap();
    let app = Nancy::new("/")
        .tracing(store.clone())
        .get("/stream", || {
            nancyrx::Response::new(nancyrx::Body::stream(futures_util::stream::iter([Ok::<
                _,
                std::io::Error,
            >(
                hyper::body::Bytes::from_static(b"data"),
            )])))
        })
        .get("/error", || {
            nancyrx::Response::new(nancyrx::Body::stream(futures_util::stream::iter([Err::<
                hyper::body::Bytes,
                _,
            >(
                std::io::Error::other("secret-stream-error"),
            )])))
        })
        .get("/pending", || {
            nancyrx::Response::new(nancyrx::Body::stream(futures_util::stream::pending::<
                Result<hyper::body::Bytes, std::io::Error>,
            >()))
        });
    Browser::new(app.clone())
        .get("/stream")
        .send()
        .await
        .unwrap()
        .assert_body("data");
    assert_eq!(store.records()[0].outcome, TraceOutcome::Completed);
    assert!(
        Browser::new(app.clone())
            .get("/error")
            .send()
            .await
            .is_err()
    );
    assert_eq!(store.records()[1].outcome, TraceOutcome::BodyError);
    let request = http::Request::builder()
        .uri("/pending")
        .body(hyper::body::Bytes::new())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(store.records().len(), 2);
    drop(response);
    assert_eq!(store.records()[2].outcome, TraceOutcome::Cancelled);
    assert!(
        !serde_json::to_string(&store.records())
            .unwrap()
            .contains("secret-stream-error")
    );
    let _ = nancyrx::Body::new(hyper::body::Bytes::new())
        .collect()
        .await
        .unwrap();
}

#[tokio::test]
async fn before_short_circuit_not_found_and_legacy_configuration_are_traced() {
    let environment = nancyrx::Environment::builder()
        .set(nancyrx::TraceConfiguration {
            enabled: true,
            ..Default::default()
        })
        .unwrap()
        .build()
        .unwrap();
    let store = environment.require::<RequestTracing>().unwrap().clone();
    let pipeline = Pipeline::new()
        .before("stop", |ctx: &Context| {
            (ctx.uri().path() == "/early").then_some(StatusCode::IM_A_TEAPOT)
        })
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .environment(environment)
            .unwrap()
            .global_pipeline(pipeline),
    );
    browser
        .get("/early")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::IM_A_TEAPOT);
    browser
        .get("/missing")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    assert_eq!(store.records().len(), 2);
    assert!(store.records().iter().all(|r| r.route.is_none()));
}

#[cfg(feature = "tracing")]
#[test]
fn native_tracing_bridge_uses_the_application_subscriber_without_private_values() {
    #[derive(Clone)]
    struct Capture(Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let captured = Capture(Arc::new(std::sync::Mutex::new(vec![])));
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            Browser::new(
                Nancy::new("/")
                    .tracing(RequestTracing::new(2).unwrap())
                    .get("/users/{id}", || "private-body"),
            )
            .get("/users/private-user?secret=query")
            .header("authorization", "Bearer private-token")
            .send()
            .await
            .unwrap()
            .assert_body("private-body");
        });
    });
    let output = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(output.contains("/users/{id}"), "{output}");
    for secret in [
        "private-body",
        "private-user",
        "private-token",
        "secret=query",
    ] {
        assert!(!output.contains(secret));
    }
}
