use hyper::{Request, body::Bytes};
use nancyrx::{
    Browser, CancellationToken, Context, Dependencies, ErrorStage, Method, Nancy, Pipeline,
    RequestControl, Response, StatusCode,
};
use std::{
    future::pending,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;
use tower::{Layer, Service, ServiceExt};

#[tokio::test]
async fn sync_and_async_routes_and_named_pipelines_share_state_order_and_errors() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let (a, b, c, d, e) = (
        log.clone(),
        log.clone(),
        log.clone(),
        log.clone(),
        log.clone(),
    );
    let global = Pipeline::new()
        .before_async("before", move |ctx| {
            let a = a.clone();
            async move {
                tokio::task::yield_now().await;
                ctx.insert(42u32);
                a.lock().unwrap().push("global-before");
                None::<StatusCode>
            }
        })
        .unwrap()
        .after_async("after", move |ctx, mut response| {
            let e = e.clone();
            async move {
                assert_eq!(ctx.extension::<u32>(), Some(42));
                e.lock().unwrap().push("global-after");
                response
                    .headers_mut()
                    .insert("x-async", "yes".parse().unwrap());
                response
            }
        })
        .unwrap();
    let local = Pipeline::new()
        .before("sync", move |_| {
            b.lock().unwrap().push("module-before");
            None::<StatusCode>
        })
        .unwrap()
        .after_async("after", move |_, response| {
            let d = d.clone();
            async move {
                d.lock().unwrap().push("module-after");
                Ok::<_, String>(response)
            }
        })
        .unwrap();
    let app = Nancy::new("/")
        .get_async("/{name}", move |ctx: Context<'static>| {
            let c = c.clone();
            async move {
                assert_eq!(ctx.extension::<u32>(), Some(42));
                c.lock().unwrap().push("handler");
                ctx.params["name"].to_string()
            }
        })
        .module_pipeline(local)
        .global_pipeline(global);
    Browser::new(app)
        .get("/hello")
        .send()
        .await
        .unwrap()
        .assert_body("hello")
        .assert_header("x-async", "yes");
    assert_eq!(
        *log.lock().unwrap(),
        [
            "global-before",
            "module-before",
            "handler",
            "module-after",
            "global-after"
        ]
    );
    let app = Nancy::new("/")
        .get_async("/", || async { Err::<String, _>("private") })
        .global_pipeline(
            Pipeline::new()
                .on_error_async("error", |ctx, error| async move {
                    assert!(ctx.resolved_route().is_some());
                    assert_eq!(error.stage, ErrorStage::Handler);
                    Some(StatusCode::IM_A_TEAPOT)
                })
                .unwrap(),
        );
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::IM_A_TEAPOT);
}

#[tokio::test]
async fn async_methods_conditions_short_circuits_and_poll_panics_obey_sync_contracts() {
    let app = Nancy::new("/")
        .get_async("/", || async { "get" })
        .post_async("/", || async { "post" })
        .put_async("/", || async { "put" })
        .patch_async("/", || async { "patch" })
        .delete_async("/", || async { "delete" })
        .head_async("/", || async { "head" })
        .options_async("/", || async { "options" })
        .route_when_async(Method::GET, "/when", |_| true, || async { "condition" });
    let browser = Browser::new(app);
    for (method, body) in [
        (Method::GET, "get"),
        (Method::POST, "post"),
        (Method::PUT, "put"),
        (Method::PATCH, "patch"),
        (Method::DELETE, "delete"),
        (Method::HEAD, ""),
        (Method::OPTIONS, "options"),
    ] {
        browser
            .request(method, "/")
            .send()
            .await
            .unwrap()
            .assert_body(body);
    }
    browser
        .get("/when")
        .send()
        .await
        .unwrap()
        .assert_body("condition");
    for hook in [false, true] {
        let hooks = Pipeline::new()
            .before_async("before", move |_| async move {
                if hook {
                    tokio::task::yield_now().await;
                    panic!("secret");
                }
                None::<StatusCode>
            })
            .unwrap()
            .on_error_async("recover", |_, error| async move {
                assert_eq!(error.message, "callback panicked");
                Some(StatusCode::BAD_GATEWAY)
            })
            .unwrap();
        Browser::new(
            Nancy::new("/")
                .get_async("/", || async {
                    tokio::task::yield_now().await;
                    panic!("secret");
                    #[allow(unreachable_code)]
                    "wrong"
                })
                .global_pipeline(hooks),
        )
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_GATEWAY);
    }
    Browser::new(
        Nancy::new("/")
            .get_async("/", || async { "must skip" })
            .module_pipeline(
                Pipeline::new()
                    .before_async("stop", |ctx| async move {
                        ctx.set_response(StatusCode::FORBIDDEN);
                        None::<StatusCode>
                    })
                    .unwrap(),
            ),
    )
    .get("/")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::FORBIDDEN);
}

struct Resource(Arc<AtomicUsize>);
impl Drop for Resource {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
fn dependencies(dropped: &Arc<AtomicUsize>) -> Dependencies {
    let dropped = dropped.clone();
    Dependencies::builder()
        .scoped(move |_| Ok(Resource(dropped.clone())))
        .unwrap()
        .build()
}
#[tokio::test]
async fn cancellation_during_route_releases_scoped_resources_and_preserves_concurrent_requests() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let entered = Arc::new(Notify::new());
    let signal = entered.clone();
    let token = CancellationToken::new();
    let parent = RequestControl::new(token.clone());
    let captured = Arc::new(Mutex::new(None));
    let saved = captured.clone();
    let app = Nancy::new("/")
        .dependencies(dependencies(&dropped))
        .get_async("/wait", move |ctx: Context<'static>| {
            let signal = signal.clone();
            let saved = saved.clone();
            async move {
                let _resource = ctx.resolve::<Resource>().unwrap();
                *saved.lock().unwrap() = Some(ctx.request_control().cancellation_token());
                signal.notify_one();
                pending::<String>().await
            }
        })
        .get("/fast", |ctx: &Context| {
            let _resource = ctx.resolve::<Resource>().unwrap();
            "fast"
        });
    let wait = tokio::spawn(
        app.clone().oneshot(
            Request::builder()
                .uri("/wait")
                .extension(parent.clone())
                .body(())
                .unwrap(),
        ),
    );
    entered.notified().await;
    Browser::new(app)
        .get("/fast")
        .send()
        .await
        .unwrap()
        .assert_body("fast");
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    token.cancel();
    assert_eq!(
        wait.await.unwrap().unwrap().status(),
        StatusCode::REQUEST_TIMEOUT
    );
    assert_eq!(dropped.load(Ordering::SeqCst), 2);
    assert!(captured.lock().unwrap().as_ref().unwrap().is_cancelled());
}
#[tokio::test]
async fn dropping_during_hook_cancels_downstream_token_runs_teardown_and_never_calls_route() {
    let entered = Arc::new(Notify::new());
    let signal = entered.clone();
    let dropped = Arc::new(AtomicUsize::new(0));
    let captured = Arc::new(Mutex::new(None));
    let saved = captured.clone();
    let ends = Arc::new(AtomicUsize::new(0));
    let end = ends.clone();
    let hooks = Pipeline::new()
        .before_async("wait", move |ctx| {
            let signal = signal.clone();
            let saved = saved.clone();
            async move {
                let _resource = ctx.resolve::<Resource>().unwrap();
                *saved.lock().unwrap() = Some(ctx.request_control().cancellation_token());
                signal.notify_one();
                pending::<Option<StatusCode>>().await
            }
        })
        .unwrap();
    let app = Nancy::new("/")
        .dependencies(dependencies(&dropped))
        .get("/", || -> &'static str {
            panic!("route ran");
        })
        .global_pipeline(hooks)
        .bootstrap()
        .request_end(move |_| {
            end.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .build()
        .unwrap();
    let task = tokio::spawn(app.oneshot(Request::new(())));
    entered.notified().await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    assert_eq!(ends.load(Ordering::SeqCst), 1);
    let token = captured.lock().unwrap().clone().unwrap();
    token.cancelled().await;
}

#[derive(Clone)]
struct WaitLayer(Arc<Notify>);
#[derive(Clone)]
struct WaitService<S>(S, Arc<Notify>);
impl<S> Layer<S> for WaitLayer {
    type Service = WaitService<S>;
    fn layer(&self, s: S) -> Self::Service {
        WaitService(s, self.0.clone())
    }
}
impl<S> Service<Request<Bytes>> for WaitService<S> {
    type Response = Response;
    type Error = String;
    type Future = std::future::Ready<Result<Response, String>>;
    fn poll_ready(
        &mut self,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), String>> {
        self.1.notify_one();
        std::task::Poll::Pending
    }
    fn call(&mut self, _: Request<Bytes>) -> Self::Future {
        panic!("called unready service")
    }
}
#[tokio::test(start_paused = true)]
async fn deadlines_bound_pending_module_readiness_and_drop_scoped_resources() {
    let entered = Arc::new(Notify::new());
    let dropped = Arc::new(AtomicUsize::new(0));
    let hooks = Pipeline::new()
        .before("resolve", |ctx| {
            ctx.resolve::<Resource>().unwrap();
            None::<StatusCode>
        })
        .unwrap();
    let app = Nancy::new("/")
        .dependencies(dependencies(&dropped))
        .get("/", || "must skip")
        .module_layer(WaitLayer(entered.clone()))
        .global_pipeline(hooks)
        .request_timeout(Duration::from_secs(5))
        .status_handler(StatusCode::GATEWAY_TIMEOUT, |ctx, _| {
            assert_eq!(
                ctx.extension::<nancyrx::RequestError>().unwrap().stage,
                ErrorStage::Timeout
            );
            "timed out"
        });
    let task = tokio::spawn(app.oneshot(Request::new(())));
    entered.notified().await;
    tokio::time::advance(Duration::from_secs(5)).await;
    assert_eq!(
        task.await.unwrap().unwrap().status(),
        StatusCode::GATEWAY_TIMEOUT
    );
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
}
#[tokio::test(start_paused = true)]
async fn downstream_calls_forward_control_and_completion_does_not_cancel_parent() {
    let parent = CancellationToken::new();
    let control = RequestControl::new(parent.clone())
        .with_deadline(tokio::time::Instant::now() + Duration::from_secs(3));
    let app = Nancy::new("/")
        .get_async("/", |ctx: Context<'static>| async move {
            let result = ctx
                .call_service(
                    tower::service_fn(|request: Request<()>| async move {
                        assert!(
                            request
                                .extensions()
                                .get::<RequestControl>()
                                .unwrap()
                                .deadline()
                                .is_some()
                        );
                        Ok::<_, String>("downstream")
                    }),
                    Request::new(()),
                )
                .await
                .unwrap();
            result.to_string()
        })
        .get_async("/error", |ctx: Context<'static>| async move {
            ctx.call_service(
                tower::service_fn(|_: Request<()>| async { Err::<String, _>("service-secret") }),
                Request::new(()),
            )
            .await
            .unwrap_err()
            .response()
        });
    let browser = Browser::new(app.clone());
    browser
        .get("/")
        .extension(control.clone())
        .send()
        .await
        .unwrap()
        .assert_body("downstream");
    assert!(!parent.is_cancelled());
    browser
        .get("/error")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
    let token = CancellationToken::new();
    let external = RequestControl::new(token.clone());
    token.cancel();
    let response = app
        .oneshot(Request::builder().extension(external).body(()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
    let deadline = RequestControl::default()
        .with_deadline(tokio::time::Instant::now() + Duration::from_secs(2));
    let task = tokio::spawn(async move { deadline.run(pending::<()>()).await });
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(2)).await;
    assert_eq!(task.await.unwrap().unwrap_err().stage, ErrorStage::Timeout);
}

#[tokio::test]
async fn async_after_and_error_failures_are_classified_without_recursion() {
    let hooks = Pipeline::new()
        .before_async_at(0, "seed", |_| async { None::<StatusCode> })
        .unwrap()
        .replace_before_async("seed", |_| async { None::<StatusCode> })
        .unwrap()
        .after_async_at(0, "fail", |_, _| async { Err::<Response, _>("private") })
        .unwrap()
        .replace_after_async("fail", |_, _| async { Err::<Response, _>("private") })
        .unwrap()
        .on_error_async_at(0, "recover", |_, e| async move {
            assert_eq!(e.stage, ErrorStage::After);
            Some(StatusCode::CONFLICT)
        })
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .get_async("/", || async { "ok" })
            .global_pipeline(hooks.clone()),
    )
    .get("/")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::CONFLICT);
    let broken = hooks
        .replace_on_error_async("recover", |_, _| async {
            Err::<Option<StatusCode>, _>("error-secret")
        })
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .get_async("/", || async { "ok" })
            .global_pipeline(broken),
    )
    .get("/")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
    .assert_body("");
}
#[cfg(feature = "macros")]
#[tokio::test]
async fn optional_macro_async_forms_use_the_same_routes() {
    let app = nancyrx::nancy! { "/" {
        get "/" => async { "Hello" };
        get "/{name}" => async |ctx| { ctx.params["name"].to_string() };
    }};
    let browser = Browser::new(app);
    browser.get("/").send().await.unwrap().assert_body("Hello");
    browser
        .get("/Nancy")
        .send()
        .await
        .unwrap()
        .assert_body("Nancy");
}
