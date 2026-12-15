use nancyrx::{
    Browser, Context, Environment, ErrorStage, IntoResponse, Nancy, Pipeline, RequestError,
    Response, StatusCode, TraceConfiguration, response,
};
#[tokio::test]
async fn custom_generated_statuses_keep_code_headers_and_selected_context() {
    let app = Nancy::new("/")
        .get("/", || "ok")
        .get("/broken", || Err::<String, _>("private"))
        .status_handler(StatusCode::NOT_FOUND, |ctx, _| {
            assert!(ctx.resolved_route().is_none());
            "custom missing"
        })
        .status_handler(StatusCode::METHOD_NOT_ALLOWED, |_, original| {
            assert_eq!(original.headers()["allow"], "GET");
            "custom method"
        })
        .status_handler(StatusCode::INTERNAL_SERVER_ERROR, |ctx, _| {
            assert_eq!(
                ctx.extension::<RequestError>().unwrap().stage,
                ErrorStage::Handler
            );
            "custom failure"
        });
    let browser = Browser::new(app);
    browser
        .get("/missing")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND)
        .assert_body("custom missing");
    browser
        .request(nancyrx::Method::POST, "/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::METHOD_NOT_ALLOWED)
        .assert_header("allow", "GET")
        .assert_body("custom method");
    browser
        .get("/broken")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("custom failure");
}
#[tokio::test]
async fn intentional_bodies_survive_and_registration_replacement_is_clone_isolated() {
    let app = Nancy::new("/")
        .get("/", || response("intentional").status(404).build().unwrap())
        .get("/empty", || StatusCode::NOT_FOUND)
        .status_handler(StatusCode::NOT_FOUND, |_, _| "old")
        .status_handler(StatusCode::NOT_FOUND, |_, _| "new");
    let changed = app
        .clone()
        .status_handler_with_body(StatusCode::NOT_FOUND, |_, _| "forced");
    Browser::new(changed)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("forced");
    let browser = Browser::new(app);
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("intentional");
    browser
        .get("/empty")
        .send()
        .await
        .unwrap()
        .assert_body("new");
    browser
        .get("/missing")
        .send()
        .await
        .unwrap()
        .assert_body("new");
}
#[tokio::test]
async fn status_renderer_panics_and_returned_errors_do_not_reenter_pipelines_or_renderers() {
    for panic in [false, true] {
        let hooks = Pipeline::new()
            .on_error("must not rerun", |_, _| -> Option<StatusCode> {
                panic!("error renderer reentered pipeline")
            })
            .unwrap();
        let app = Nancy::new("/")
            .status_handler(
                StatusCode::NOT_FOUND,
                move |_, _| -> Result<&'static str, &'static str> {
                    if panic {
                        panic!("renderer-secret");
                    }
                    Err("renderer-secret")
                },
            )
            .status_handler(StatusCode::INTERNAL_SERVER_ERROR, |_, _| -> &'static str {
                panic!("recursive renderer")
            })
            .global_pipeline(hooks);
        Browser::new(app)
            .get("/")
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
            .assert_body("");
    }
}
#[tokio::test]
async fn production_hides_details_and_explicit_trace_setting_controls_debug_and_release() {
    for show in [false, true] {
        let env = Environment::builder()
            .set(TraceConfiguration {
                enabled: false,
                display_error_traces: show,
            })
            .unwrap()
            .build()
            .unwrap();
        let app = Nancy::new("/")
            .get("/", || Err::<String, _>("database-password=<secret>"))
            .get("/panic", || -> &'static str {
                panic!("panic-secret");
            })
            .environment(env)
            .unwrap();
        let browser = Browser::new(app);
        let result = browser.get("/").send().await.unwrap();
        result.assert_status(StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            result
                .text()
                .unwrap()
                .contains("database-password=<secret>"),
            show
        );
        if show {
            result.assert_header("content-type", "text/plain; charset=utf-8");
        } else {
            result.assert_body("");
        }
        let panic = browser.get("/panic").send().await.unwrap();
        assert!(!panic.text().unwrap().contains("panic-secret"));
    }
}
#[tokio::test]
async fn classified_binding_rendering_and_pipeline_failures_share_error_contract() {
    for stage in [
        ErrorStage::Binding,
        ErrorStage::Rendering,
        ErrorStage::Before,
        ErrorStage::After,
    ] {
        let hooks = Pipeline::new()
            .before("before", move |_| {
                if stage == ErrorStage::Before {
                    Err("before-secret")
                } else {
                    Ok(None::<StatusCode>)
                }
            })
            .unwrap()
            .after("after", move |_, _: &mut Response| {
                if stage == ErrorStage::After {
                    Err("after-secret")
                } else {
                    Ok(())
                }
            })
            .unwrap()
            .on_error("recover", move |ctx, e| {
                assert_eq!(e.stage, stage);
                assert_eq!(ctx.extension::<RequestError>().unwrap().stage, stage);
                Some(StatusCode::UNPROCESSABLE_ENTITY)
            })
            .unwrap();
        let app = Nancy::new("/")
            .get("/", move || {
                if matches!(stage, ErrorStage::Binding | ErrorStage::Rendering) {
                    RequestError::new(stage, "private").response()
                } else {
                    "ok".into_response()
                }
            })
            .global_pipeline(hooks)
            .status_handler(
                StatusCode::UNPROCESSABLE_ENTITY,
                |_: &Context, _| "safe error",
            );
        Browser::new(app)
            .get("/")
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::UNPROCESSABLE_ENTITY)
            .assert_body("safe error");
    }
}
