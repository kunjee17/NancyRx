use nancyrx::{
    Browser, Context, ErrorStage, Method, Nancy, Pipeline, PipelineStage, RequestError, StatusCode,
};
use std::sync::{Arc, Mutex};
fn push(log: &Arc<Mutex<Vec<&'static str>>>, event: &'static str) {
    log.lock().unwrap().push(event);
}
#[tokio::test]
async fn global_before_after_cover_success_not_found_and_method_errors() {
    for (method, path, status, handled) in [
        (Method::GET, "/", StatusCode::OK, true),
        (Method::GET, "/missing", StatusCode::NOT_FOUND, false),
        (Method::POST, "/", StatusCode::METHOD_NOT_ALLOWED, false),
    ] {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (a, b, h) = (log.clone(), log.clone(), log.clone());
        let pipeline = Pipeline::new()
            .before("before", move |ctx| {
                assert!(ctx.resolved_route().is_none());
                ctx.insert(42u32);
                push(&a, "before");
                None::<StatusCode>
            })
            .unwrap()
            .after("after", move |ctx, response: &mut nancyrx::Response| {
                assert_eq!(ctx.response_status(), Some(status));
                assert_eq!(ctx.resolved_route().is_some(), handled);
                push(&b, "after");
                response
                    .headers_mut()
                    .insert("x-global", "yes".parse().unwrap());
            })
            .unwrap();
        let app = Nancy::new("/")
            .get("/", move |ctx: &Context| {
                assert_eq!(ctx.extension::<u32>(), Some(42));
                push(&h, "handler");
                "ok"
            })
            .global_pipeline(pipeline);
        Browser::new(app)
            .request(method, path)
            .send()
            .await
            .unwrap()
            .assert_status(status)
            .assert_header("x-global", "yes");
        assert_eq!(
            *log.lock().unwrap(),
            if handled {
                vec!["before", "handler", "after"]
            } else {
                vec!["before", "after"]
            }
        );
    }
}
#[tokio::test]
async fn before_short_circuit_skips_later_hooks_and_route_but_runs_after() {
    let pipeline = Pipeline::new()
        .before("stop", |_| Some(StatusCode::FORBIDDEN))
        .unwrap()
        .before("skip", |_| -> Option<StatusCode> {
            panic!("later before ran")
        })
        .unwrap()
        .after("after", |ctx, response: &mut nancyrx::Response| {
            assert_eq!(ctx.response_status(), Some(StatusCode::FORBIDDEN));
            response
                .headers_mut()
                .insert("x-after", "yes".parse().unwrap());
        })
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .get("/", || -> &'static str { panic!("handler ran") })
            .before(|_| -> Option<StatusCode> { panic!("module ran") })
            .global_pipeline(pipeline),
    )
    .get("/")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::FORBIDDEN)
    .assert_header("x-after", "yes");
}
#[tokio::test]
async fn named_insertion_replacement_removal_and_duplicate_errors_are_checked() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let (a, b) = (log.clone(), log.clone());
    let pipeline = Pipeline::new()
        .before("second", move |_| {
            push(&b, "second");
            None::<StatusCode>
        })
        .unwrap()
        .before_at(0, "first", |_| None::<StatusCode>)
        .unwrap()
        .replace_before("first", move |_| {
            push(&a, "first");
            None::<StatusCode>
        })
        .unwrap()
        .after("unused", |_, _: &mut nancyrx::Response| {})
        .unwrap()
        .remove(PipelineStage::After, "unused")
        .unwrap();
    Browser::new(Nancy::new("/").get("/", || "ok").global_pipeline(pipeline))
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
    assert_eq!(*log.lock().unwrap(), ["first", "second"]);
    assert!(
        Pipeline::new()
            .before("x", |_| None::<StatusCode>)
            .unwrap()
            .before("x", |_| None::<StatusCode>)
            .is_err()
    );
    assert!(
        Pipeline::new()
            .before_at(1, "x", |_| None::<StatusCode>)
            .is_err()
    );
    assert!(
        Pipeline::new()
            .remove(PipelineStage::Before, "missing")
            .is_err()
    );
}
#[tokio::test]
async fn before_handler_and_after_failures_route_once_to_on_error_without_after_restart() {
    for stage in [ErrorStage::Before, ErrorStage::Handler, ErrorStage::After] {
        let pipeline = Pipeline::new()
            .before("before", move |_| {
                if stage == ErrorStage::Before {
                    Err(RequestError::new(stage, "secret"))
                } else {
                    Ok(None::<StatusCode>)
                }
            })
            .unwrap()
            .after("after", move |_, _: &mut nancyrx::Response| {
                if stage == ErrorStage::After {
                    panic!("secret");
                }
                if stage != ErrorStage::After {
                    panic!("After ran after failure");
                }
            })
            .unwrap()
            .on_error("error", move |ctx, error| {
                assert_eq!(error.stage, stage);
                assert_eq!(ctx.resolved_route().is_some(), stage != ErrorStage::Before);
                Some(StatusCode::IM_A_TEAPOT)
            })
            .unwrap();
        Browser::new(
            Nancy::new("/")
                .get("/", move || {
                    if stage == ErrorStage::Handler {
                        Err("secret")
                    } else {
                        Ok("ok")
                    }
                })
                .global_pipeline(pipeline),
        )
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::IM_A_TEAPOT)
        .assert_body("");
    }
}
#[tokio::test]
async fn error_hook_failure_is_not_recursive_and_rejected_candidate_state_is_isolated() {
    let pipeline = Pipeline::new()
        .before("seed", |ctx| {
            ctx.insert(42u32);
            None::<StatusCode>
        })
        .unwrap()
        .on_error("broken", |_, _| Err::<Option<StatusCode>, _>("private"))
        .unwrap();
    let app = Nancy::new("/")
        .get_when(
            "/{id}",
            |_| true,
            |ctx: &Context| {
                assert_eq!(ctx.extension::<u32>(), Some(42));
                "ok"
            },
        )
        .get_when(
            "/{id}",
            |ctx| {
                ctx.insert(13u32);
                false
            },
            || "wrong",
        )
        .get("/fail", || Err::<String, _>("secret"))
        .global_pipeline(pipeline);
    let browser = Browser::new(app);
    browser.get("/42").send().await.unwrap().assert_body("ok");
    browser
        .get("/fail")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
}

struct FailingResolver;
impl nancyrx::RouteResolver for FailingResolver {
    fn resolve(
        &self,
        _: &nancyrx::ResolveRequest<'_>,
        _: &[nancyrx::RouteCandidate<'_>],
    ) -> Result<Vec<usize>, nancyrx::RoutingError> {
        Err(nancyrx::RoutingError("private".into()))
    }
}
#[tokio::test]
async fn resolver_failures_enter_on_error_without_claiming_a_selected_route() {
    let hooks = Pipeline::new()
        .on_error("routing", |ctx, error| {
            assert_eq!(error.stage, ErrorStage::Routing);
            assert!(ctx.resolved_route().is_none());
            Some(StatusCode::SERVICE_UNAVAILABLE)
        })
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .get("/", || -> &'static str {
                panic!("resolver failure dispatched")
            })
            .resolver(FailingResolver)
            .global_pipeline(hooks),
    )
    .get("/")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::SERVICE_UNAVAILABLE)
    .assert_body("");
}
