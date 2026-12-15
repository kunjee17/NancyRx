use hyper::{Request, body::Bytes};
use nancyrx::{
    Browser, Context, Environment, ErrorStage, IntoResponse, ModuleEndpoint, Nancy, Pipeline,
    Response, StatusCode, TransportConfiguration,
};
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context as TaskContext, Poll},
};
use tower::{Layer, Service, ServiceExt};
type Log = Arc<Mutex<Vec<&'static str>>>;
fn event(log: &Log, value: &'static str) {
    log.lock().unwrap().push(value);
}
#[derive(Clone)]
struct TraceLayer {
    log: Log,
    label: &'static str,
    fail: bool,
}
#[derive(Clone)]
struct Trace<S> {
    inner: S,
    layer: TraceLayer,
    pending: bool,
    ready: bool,
}
impl<S> Layer<S> for TraceLayer {
    type Service = Trace<S>;
    fn layer(&self, inner: S) -> Self::Service {
        Trace {
            inner,
            layer: self.clone(),
            pending: true,
            ready: false,
        }
    }
}
impl<S> Service<Request<Bytes>> for Trace<S>
where
    S: Service<Request<Bytes>, Response = Response> + Send,
    S::Future: Send + 'static,
    S::Error: std::fmt::Display,
{
    type Response = Response;
    type Error = String;
    type Future = Pin<Box<dyn Future<Output = Result<Response, String>> + Send>>;
    fn poll_ready(&mut self, cx: &mut TaskContext<'_>) -> Poll<Result<(), String>> {
        if self.pending {
            self.pending = false;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        if self.layer.fail {
            return Poll::Ready(Err("private ready error".into()));
        }
        self.inner.poll_ready(cx).map(|r| {
            r.map(|()| {
                self.ready = true;
            })
            .map_err(|e| e.to_string())
        })
    }
    fn call(&mut self, mut request: Request<Bytes>) -> Self::Future {
        assert!(self.ready, "call without readiness on this instance");
        self.ready = false;
        event(&self.layer.log, self.layer.label);
        if request.headers().contains_key("x-middleware-error") {
            return Box::pin(async { Err("private call error".into()) });
        }
        request
            .headers_mut()
            .insert("x-module", "yes".parse().unwrap());
        request.extensions_mut().insert(42u32);
        let future = self.inner.call(request);
        let log = self.layer.log.clone();
        Box::pin(async move {
            let mut response = future.await.map_err(|e| e.to_string())?;
            event(&log, "tower-after");
            response
                .headers_mut()
                .insert("x-tower", "yes".parse().unwrap());
            Ok(response)
        })
    }
}
#[tokio::test]
async fn global_selection_tower_factories_module_handler_after_order_and_payload() {
    let log = Log::default();
    let (gb, ga, mb, ma, f, h, c) = (
        log.clone(),
        log.clone(),
        log.clone(),
        log.clone(),
        log.clone(),
        log.clone(),
        log.clone(),
    );
    let module = Nancy::new("/m")
        .module_layer(TraceLayer {
            log: log.clone(),
            label: "tower-before",
            fail: false,
        })
        .state(move || {
            event(&f, "factory");
            9u16
        })
        .module_pipeline(
            Pipeline::new()
                .before("before", move |ctx| {
                    event(&mb, "module-before");
                    assert_eq!(ctx.extension::<u16>(), Some(9));
                    assert_eq!(ctx.extension::<u32>(), Some(42));
                    assert_eq!(ctx.header("x-module"), Some("yes"));
                    None::<StatusCode>
                })
                .unwrap()
                .after("after", move |_, response: &mut Response| {
                    event(&ma, "module-after");
                    response
                        .headers_mut()
                        .insert("x-after", "module".parse().unwrap());
                })
                .unwrap(),
        )
        .get_when(
            "/{id}",
            move |_| {
                event(&c, "condition");
                true
            },
            move |ctx: &Context| {
                event(&h, "handler");
                assert_eq!(ctx.param("id"), Some("1"));
                assert_eq!(ctx.body(), "payload");
                "ok"
            },
        );
    let app = Nancy::new("/").include(module).global_pipeline(
        Pipeline::new()
            .before("before", move |_| {
                event(&gb, "global-before");
                None::<StatusCode>
            })
            .unwrap()
            .after("after", move |_, _: &mut Response| {
                event(&ga, "global-after")
            })
            .unwrap(),
    );
    let response = app
        .oneshot(
            Request::builder()
                .uri("/m/1")
                .body(Bytes::from_static(b"payload"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-after"], "module");
    assert_eq!(
        *log.lock().unwrap(),
        [
            "global-before",
            "condition",
            "tower-before",
            "factory",
            "module-before",
            "handler",
            "module-after",
            "tower-after",
            "global-after"
        ]
    );
}
#[tokio::test]
async fn module_short_circuits_and_after_mutation_do_not_leak_to_other_modules_or_clones() {
    let hooks = Pipeline::new()
        .before("stop", |_| Some(StatusCode::FORBIDDEN))
        .unwrap()
        .after("after", |_, r: &mut Response| {
            r.headers_mut().insert("x-module", "yes".parse().unwrap());
        })
        .unwrap();
    let module = Nancy::new("/m").get("/", || "original");
    let changed = module.clone().module_pipeline(hooks);
    Browser::new(module)
        .get("/m")
        .send()
        .await
        .unwrap()
        .assert_body("original");
    let browser = Browser::new(Nancy::new("/").include(changed).get("/", || "parent"));
    browser
        .get("/m")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN)
        .assert_header("x-module", "yes");
    let other = browser.get("/").send().await.unwrap();
    other.assert_body("parent");
    assert!(other.headers.get("x-module").is_none());
}
#[tokio::test]
async fn module_errors_handle_each_stage_and_fall_back_to_global_once() {
    for stage in [
        ErrorStage::Dependency,
        ErrorStage::Before,
        ErrorStage::Handler,
        ErrorStage::After,
    ] {
        let hits = Arc::new(Mutex::new(0));
        let hit = hits.clone();
        let hooks = Pipeline::new()
            .before("before", move |_| {
                if stage == ErrorStage::Before {
                    panic!("secret");
                }
                None::<StatusCode>
            })
            .unwrap()
            .after("after", move |_, _: &mut Response| {
                if stage == ErrorStage::After {
                    panic!("secret");
                }
            })
            .unwrap()
            .on_error("local", move |_, e| {
                assert_eq!(e.stage, stage);
                *hit.lock().unwrap() += 1;
                None::<StatusCode>
            })
            .unwrap();
        let global = Pipeline::new()
            .on_error("global", |_, _| Some(StatusCode::IM_A_TEAPOT))
            .unwrap();
        let module = Nancy::new("/m")
            .state(move || {
                if stage == ErrorStage::Dependency {
                    panic!("secret");
                }
                1u32
            })
            .get("/", move || {
                if stage == ErrorStage::Handler {
                    Err("secret")
                } else {
                    Ok("ok")
                }
            })
            .module_pipeline(hooks);
        Browser::new(Nancy::new("/").include(module).global_pipeline(global))
            .get("/m")
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::IM_A_TEAPOT);
        assert_eq!(*hits.lock().unwrap(), 1);
    }
}

#[tokio::test]
async fn handled_module_error_resumes_global_after_and_failed_error_hook_uses_global_error() {
    for broken in [false, true] {
        let module = Nancy::new("/m")
            .get("/", || Err::<String, _>("private"))
            .module_pipeline(
                Pipeline::new()
                    .on_error("local", move |_, _| {
                        if broken {
                            Err("local failure")
                        } else {
                            Ok(Some(StatusCode::CONFLICT))
                        }
                    })
                    .unwrap(),
            );
        let global = Pipeline::new()
            .after("after", |_, response: &mut Response| {
                response
                    .headers_mut()
                    .insert("x-resumed", "yes".parse().unwrap());
            })
            .unwrap()
            .on_error("global", |_, error| {
                assert_eq!(error.stage, ErrorStage::OnError);
                Some(StatusCode::BAD_GATEWAY)
            })
            .unwrap();
        let response = Browser::new(Nancy::new("/").include(module).global_pipeline(global))
            .get("/m")
            .send()
            .await
            .unwrap();
        response.assert_status(if broken {
            StatusCode::BAD_GATEWAY
        } else {
            StatusCode::CONFLICT
        });
        assert_eq!(response.headers.contains_key("x-resumed"), !broken);
    }
}
#[tokio::test]
async fn nested_layers_preserve_order_and_readiness_and_map_service_failures() {
    let log = Log::default();
    let app = Nancy::new("/")
        .get("/", || "ok")
        .module_layer(TraceLayer {
            log: log.clone(),
            label: "inner",
            fail: false,
        })
        .module_layer(TraceLayer {
            log: log.clone(),
            label: "outer",
            fail: false,
        })
        .module_pipeline(
            Pipeline::new()
                .on_error("error", |_, e| {
                    assert_eq!(e.stage, ErrorStage::Middleware);
                    Some(StatusCode::BAD_GATEWAY)
                })
                .unwrap(),
        );
    app.clone()
        .oneshot(Request::new(Bytes::new()))
        .await
        .unwrap();
    assert_eq!(
        *log.lock().unwrap(),
        ["outer", "inner", "tower-after", "tower-after"]
    );
    let response = app
        .oneshot(
            Request::builder()
                .header("x-middleware-error", "yes")
                .body(())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let app = Nancy::new("/").get("/", || "bad").module_layer(TraceLayer {
        log,
        label: "unused",
        fail: true,
    });
    assert_eq!(
        app.oneshot(Request::new(())).await.unwrap().status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
    let mut endpoint = ModuleEndpoint;
    assert!(endpoint.call(Request::new(Bytes::new())).await.is_err());
}
#[tokio::test]
async fn request_body_limit_applies_to_buffered_and_http_body_inputs() {
    let env = Environment::builder()
        .set(TransportConfiguration { max_body_bytes: 3 })
        .unwrap()
        .build()
        .unwrap();
    let app = Nancy::new("/")
        .get("/", |ctx: &Context| ctx.body().clone())
        .environment(env)
        .unwrap();
    for (bytes, status) in [
        ("abc", StatusCode::OK),
        ("abcd", StatusCode::PAYLOAD_TOO_LARGE),
    ] {
        assert_eq!(
            app.clone()
                .oneshot(Request::new(bytes.to_string()))
                .await
                .unwrap()
                .status(),
            status
        );
        assert_eq!(
            app.clone()
                .oneshot(Request::new(http_body_util::Full::new(
                    Bytes::copy_from_slice(bytes.as_bytes())
                )))
                .await
                .unwrap()
                .status(),
            status
        );
    }
    assert!(
        Environment::builder()
            .set(TransportConfiguration { max_body_bytes: 0 })
            .unwrap()
            .build()
            .is_err()
    );
    assert_eq!(
        app.oneshot(Request::new(vec![1u8, 2]))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let _ = StatusCode::OK.into_response();
}
