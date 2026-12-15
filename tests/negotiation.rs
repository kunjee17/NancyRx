use nancyrx::{
    Browser, Context, MatchResult, Nancy, NegotiationConfiguration, Pipeline, ProcessorContext,
    ProcessorMatch, RequestError, Response, ResponseProcessor, ResponseProcessors, StatusCode,
    negotiate, response,
};
use serde_json::json;
struct TextProcessor {
    label: &'static str,
    decline: bool,
    fail: bool,
    exact: bool,
}
impl ResponseProcessor for TextProcessor {
    fn media_types(&self) -> Vec<String> {
        vec!["text/plain".into(), "text/html".into()]
    }
    fn extensions(&self) -> Vec<(String, String)> {
        vec![("txt".into(), "text/plain".into())]
    }
    fn matches(&self, ctx: &ProcessorContext) -> ProcessorMatch {
        ProcessorMatch {
            model: if ctx.model.is::<String>() {
                if self.exact {
                    MatchResult::Exact
                } else {
                    MatchResult::DontCare
                }
            } else {
                MatchResult::NoMatch
            },
            media: MatchResult::Exact,
        }
    }
    fn process(&self, ctx: &ProcessorContext) -> Result<Option<Response>, RequestError> {
        if self.fail {
            return Err(RequestError::new(
                nancyrx::ErrorStage::Rendering,
                "processor secret",
            ));
        }
        if self.decline {
            return Ok(None);
        }
        Ok(Some(
            response(format!(
                "{}:{}:{}",
                self.label,
                ctx.model.downcast_ref::<String>().unwrap(),
                ctx.view.unwrap_or("none")
            ))
            .content_type(ctx.media)
            .build()
            .unwrap(),
        ))
    }
}
fn processors() -> ResponseProcessors {
    ResponseProcessors::new()
        .register(
            "text",
            TextProcessor {
                label: "text",
                decline: false,
                fail: false,
                exact: true,
            },
        )
        .unwrap()
}
#[tokio::test]
async fn accept_quality_exclusions_wildcards_vendor_suffixes_and_invalid_headers() {
    let browser = Browser::new(Nancy::new("/").get("/", || negotiate(json!({"name":"Nancy"}))));
    for (accept, status, media) in [
        ("application/json", 200, "application/json"),
        (
            "application/xml;q=0.9,application/json;q=0.2",
            200,
            "application/xml",
        ),
        ("application/*", 200, "application/json"),
        ("*/*", 200, "application/json"),
        (
            "application/vnd.demo+json",
            200,
            "application/vnd.demo+json",
        ),
        ("application/json;q=0,*/*;q=1", 200, "application/xml"),
        ("application/*+json,application/json;q=0", 406, ""),
        ("application/json;q=0,application/xml;q=0", 406, ""),
        ("image/png", 406, ""),
        ("bad header", 406, ""),
        ("application/json;q=NaN", 406, ""),
        ("application/json;q=1.1", 406, ""),
        ("application/json;q=0.1234", 406, ""),
        (
            "application/xml;q=0.5,application/json;q=0.5",
            200,
            "application/xml",
        ),
    ] {
        let r = browser
            .get("/")
            .header("accept", accept)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status.as_u16(), status, "{accept}");
        r.assert_header("vary", "Accept");
        if status == 200 {
            assert!(
                r.headers["content-type"]
                    .to_str()
                    .unwrap()
                    .starts_with(media),
                "{accept}"
            );
        }
    }
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK);
    browser
        .get("/")
        .header("accept", "application/json;q=0., application/xml;q=1.000")
        .send()
        .await
        .unwrap()
        .assert_header("content-type", "application/xml; charset=utf-8");
}
#[tokio::test]
async fn explicit_responses_bypass_processors_and_negotiation_sets_alternative_links() {
    let browser = Browser::new(
        Nancy::new("/")
            .response_processors(processors())
            .get("/explicit", || {
                response("explicit")
                    .content_type("text/custom")
                    .header("vary", "Origin")
                    .build()
            })
            .get("/data", || negotiate("model".to_string())),
    );
    browser
        .get("/explicit")
        .header("accept", "image/png")
        .send()
        .await
        .unwrap()
        .assert_body("explicit")
        .assert_header("vary", "Origin")
        .assert_header("content-type", "text/custom");
    let r = browser
        .get("/data")
        .header("accept", "application/json,application/xml")
        .send()
        .await
        .unwrap();
    r.assert_header("vary", "Accept");
    assert!(r.headers["link"].to_str().unwrap().contains("/data.xml"));
}
#[tokio::test]
async fn processors_prioritize_model_matches_stably_and_allow_declining() {
    let registry = ResponseProcessors::new()
        .register(
            "fallback",
            TextProcessor {
                label: "fallback",
                decline: false,
                fail: false,
                exact: false,
            },
        )
        .unwrap()
        .register(
            "decline",
            TextProcessor {
                label: "decline",
                decline: true,
                fail: false,
                exact: true,
            },
        )
        .unwrap()
        .register(
            "exact",
            TextProcessor {
                label: "exact",
                decline: false,
                fail: false,
                exact: true,
            },
        )
        .unwrap()
        .register(
            "later",
            TextProcessor {
                label: "later",
                decline: false,
                fail: false,
                exact: true,
            },
        )
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .response_processors(registry.clone())
            .get("/", || negotiate("model".to_string()))
            .get("/unsupported", || negotiate(42)),
    );
    browser
        .get("/")
        .header("accept", "text/plain")
        .send()
        .await
        .unwrap()
        .assert_body("exact:model:none");
    browser
        .get("/unsupported")
        .header("accept", "text/plain")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_ACCEPTABLE);
    assert!(
        registry
            .clone()
            .register(
                "exact",
                TextProcessor {
                    label: "duplicate",
                    decline: false,
                    fail: false,
                    exact: true
                }
            )
            .is_err()
    );
    assert!(
        registry
            .clone()
            .replace(
                "missing",
                TextProcessor {
                    label: "missing",
                    decline: false,
                    fail: false,
                    exact: true
                }
            )
            .is_err()
    );
    let changed = registry
        .replace(
            "exact",
            TextProcessor {
                label: "replaced",
                decline: false,
                fail: false,
                exact: true,
            },
        )
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .response_processors(changed)
            .get("/", || negotiate("model".to_string())),
    )
    .get("/")
    .header("accept", "text/plain")
    .send()
    .await
    .unwrap()
    .assert_body("replaced:model:none");
}
#[tokio::test]
async fn route_controls_specific_models_views_allowed_ranges_and_final_metadata() {
    let browser = Browser::new(
        Nancy::new("/")
            .response_processors(processors())
            .get("/", || {
                negotiate(json!({"default":true}))
                    .for_media("text/*", "specific".to_string())
                    .unwrap()
                    .allowed(["text/*"])
                    .unwrap()
                    .view("users/show")
                    .status(StatusCode::CREATED)
                    .header("content-type", "text/override")
                    .unwrap()
                    .header("vary", "Origin")
                    .unwrap()
            })
            .get("/full", || {
                negotiate(1)
                    .allowed(["image/*"])
                    .unwrap()
                    .full_negotiation()
            }),
    );
    browser
        .get("/")
        .header("accept", "text/plain")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::CREATED)
        .assert_header("content-type", "text/override")
        .assert_body("text:specific:users/show");
    browser
        .get("/")
        .header("accept", "application/json")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_ACCEPTABLE);
    browser
        .get("/full")
        .header("accept", "application/json")
        .send()
        .await
        .unwrap()
        .assert_body("1");
    assert!(negotiate(1).allowed(["invalid"]).is_err());
    assert!(negotiate(1).for_media("invalid", 2).is_err());
    assert!(negotiate(1).header("x", "\r\n").is_err());
}
#[tokio::test]
async fn processor_errors_reach_module_error_pipeline_before_after_hooks() {
    let registry = ResponseProcessors::new()
        .register(
            "failure",
            TextProcessor {
                label: "bad",
                decline: false,
                fail: true,
                exact: true,
            },
        )
        .unwrap();
    let hooks = Pipeline::new()
        .after(
            "must not run",
            |_, _: &mut Response| -> Result<(), &'static str> {
                panic!("After ran after processor failure")
            },
        )
        .unwrap()
        .on_error("recover", |_, error| {
            assert_eq!(error.stage, nancyrx::ErrorStage::Rendering);
            Some(StatusCode::IM_A_TEAPOT)
        })
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .response_processors(registry)
            .module_pipeline(hooks)
            .get("/", || negotiate("model".to_string())),
    )
    .get("/")
    .header("accept", "text/plain")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::IM_A_TEAPOT);
}
#[tokio::test]
async fn extension_routes_restore_literal_filenames_and_preserve_original_request() {
    let browser = Browser::new(
        Nancy::new("/")
            .response_processors(processors())
            .get("/data", |ctx: &Context| {
                assert!(ctx.original_uri().path().starts_with("/data."));
                assert_eq!(ctx.header("accept"), Some("image/png"));
                negotiate("data".to_string())
            })
            .get("/literal.json", || "literal")
            .get("/unknown.abc", || "unknown")
            .get("/intentional", || StatusCode::NOT_FOUND),
    );
    for (path, expected) in [
        ("/data.json", "\"data\""),
        ("/data.txt", "text:data:none"),
        ("/literal.json", "literal"),
        ("/unknown.abc", "unknown"),
    ] {
        browser
            .get(path)
            .header("accept", "image/png")
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
    browser
        .get("/none.json")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    let mut config = NegotiationConfiguration::default();
    config.extensions_enabled = false;
    Browser::new(
        Nancy::new("/")
            .negotiation(config)
            .get("/data", || negotiate(1)),
    )
    .get("/data.json")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::NOT_FOUND);
}
#[tokio::test]
async fn blank_browser_html_and_custom_coercions_are_configurable_and_respect_q_zero() {
    let browser = Browser::new(
        Nancy::new("/")
            .response_processors(processors())
            .get("/", || negotiate("model".to_string())),
    );
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_header("content-type", "text/html");
    browser
        .get("/")
        .header("accept", "application/json;q=0.9,text/html;q=0.8")
        .send()
        .await
        .unwrap()
        .assert_header("content-type", "text/html");
    browser
        .get("/")
        .header("accept", "application/json,text/html;q=0")
        .send()
        .await
        .unwrap()
        .assert_header("content-type", "application/json; charset=utf-8");
    let mut config = NegotiationConfiguration::default();
    config.coerce_blank = false;
    config.boost_html = false;
    Browser::new(
        Nancy::new("/")
            .negotiation(config)
            .get("/", || negotiate(1)),
    )
    .get("/")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::NOT_ACCEPTABLE);
    let config = NegotiationConfiguration::default().coerce(|ctx, raw| {
        assert_eq!(ctx.header("accept"), Some("custom"));
        assert_eq!(raw, "custom");
        "application/json".into()
    });
    Browser::new(
        Nancy::new("/")
            .negotiation(config)
            .get("/", || negotiate(1)),
    )
    .get("/")
    .header("accept", "custom")
    .send()
    .await
    .unwrap()
    .assert_body("1");
}

#[tokio::test]
async fn browser_coercion_extension_mapping_and_literal_404_boundaries() {
    let mut config = NegotiationConfiguration::default();
    config.coerce_browsers = true;
    let browser = Browser::new(
        Nancy::new("/")
            .response_processors(processors())
            .negotiation(config)
            .get("/", || negotiate("model".to_string())),
    );
    browser
        .get("/")
        .header("user-agent", "AppleWebKit")
        .header("accept", "application/xml, text/html;q=0.1")
        .send()
        .await
        .unwrap()
        .assert_header("content-type", "text/html");
    browser
        .get("/")
        .header("user-agent", "AppleWebKit")
        .header("accept", "application/json, text/html;q=0")
        .send()
        .await
        .unwrap()
        .assert_header("content-type", "application/json; charset=utf-8");
    let config = NegotiationConfiguration::default()
        .mapping("data", "application/json")
        .unwrap();
    assert!(
        NegotiationConfiguration::default()
            .mapping("bad/ext", "application/json")
            .is_err()
    );
    let browser = Browser::new(
        Nancy::new("/")
            .negotiation(config)
            .get("/value", || negotiate(2))
            .get("/intentional", || StatusCode::NOT_FOUND)
            .get("/intentional.json", || "must not fallback"),
    );
    browser
        .get("/value.data")
        .send()
        .await
        .unwrap()
        .assert_body("2");
    browser
        .get("/intentional.json")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND)
        .assert_body("");
    browser
        .get("/value")
        .header("accept", &vec!["application/json"; 129].join(","))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_ACCEPTABLE);
}

#[tokio::test]
async fn alternate_links_do_not_interpret_path_text_as_link_parameters() {
    let browser = Browser::new(Nancy::new("/").get("/{value}", || negotiate(1)));
    let response = browser
        .get("/safe%3Epath")
        .header("accept", "application/json,application/xml")
        .send()
        .await
        .unwrap();
    assert!(
        response.headers["link"]
            .to_str()
            .unwrap()
            .contains("/safe%3Epath.xml")
    );
    if let Ok(response) = browser
        .get("/a>b")
        .header("accept", "application/json,application/xml")
        .send()
        .await
    {
        assert!(!response.headers.contains_key("link"));
    }
}
