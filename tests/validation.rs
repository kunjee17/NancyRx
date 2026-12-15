use nancyrx::{
    Browser, Context, IntoResponse, Method, ModelError, Nancy, Pipeline, StatusCode,
    ValidationContext, ValidationError, ValidationFailure, ValidationLocale,
    ValidationRegistrationError, ValidationResult, Validator, Validators,
};
use serde::Deserialize;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Deserialize)]
struct User {
    name: String,
    age: u8,
}
fn validators() -> Validators {
    Validators::new()
        .check::<User>("name", |user, _| {
            ValidationResult::new(if user.name.trim().is_empty() {
                vec![
                    ValidationError::new("name", "required", "Give your name"),
                    ValidationError::new("name", "length", "Name too short"),
                ]
            } else {
                vec![]
            })
        })
        .unwrap()
        .check::<User>("age", |user, _| {
            ValidationResult::new(if user.age < 18 {
                vec![ValidationError::model("adult", "Adults only")]
            } else {
                vec![]
            })
        })
        .unwrap()
}
fn invalid() -> ValidationFailure {
    ValidationFailure::invalid(ValidationResult::new([ValidationError::new(
        "address.city",
        "required",
        "City required",
    )]))
}

#[tokio::test]
async fn guarded_sync_and_async_handlers_never_run_for_binding_or_validation_failures() {
    let count = Arc::new(AtomicUsize::new(0));
    let (a, b, c, d) = (count.clone(), count.clone(), count.clone(), count.clone());
    let app = Nancy::new("/")
        .validators(validators())
        .post_validated("/sync", move |user: User| {
            a.fetch_add(1, Ordering::SeqCst);
            user.name
        })
        .route_validated(Method::PUT, "/context", move |user: User, ctx: &Context| {
            assert_eq!(ctx.method(), Method::PUT);
            b.fetch_add(1, Ordering::SeqCst);
            user.name
        })
        .post_validated_async("/async", move |user: User| {
            c.fetch_add(1, Ordering::SeqCst);
            async move { user.name }
        })
        .route_validated_async(
            Method::PUT,
            "/async-context",
            move |user: User, ctx: Context<'static>| {
                d.fetch_add(1, Ordering::SeqCst);
                async move {
                    assert_eq!(ctx.method(), Method::PUT);
                    user.name
                }
            },
        );
    let browser = Browser::new(app);
    for (method, path) in [
        (Method::POST, "/sync"),
        (Method::PUT, "/context"),
        (Method::POST, "/async"),
        (Method::PUT, "/async-context"),
    ] {
        for (body, status) in [
            ("not-json", StatusCode::BAD_REQUEST),
            (r#"{"name":"A","age":999}"#, StatusCode::BAD_REQUEST),
            (r#"{"name":"","age":12}"#, StatusCode::UNPROCESSABLE_ENTITY),
        ] {
            let response = browser
                .request(method.clone(), path)
                .header("content-type", "application/json")
                .body(body)
                .send()
                .await
                .unwrap();
            response.assert_status(status);
            if status == StatusCode::UNPROCESSABLE_ENTITY {
                let value: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
                assert_eq!(value["errors"].as_array().unwrap().len(), 3);
                assert_eq!(value["code"], "validation_failed");
            }
        }
        browser
            .request(method, path)
            .header("content-type", "application/json")
            .body(r#"{"name":"Ada","age":18}"#)
            .send()
            .await
            .unwrap()
            .assert_body("Ada");
    }
    assert_eq!(count.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn explicit_combined_and_result_responses_agree_and_prefix_errors() {
    let browser = Browser::new(
        Nancy::new("/")
            .validators(validators())
            .post(
                "/explicit",
                |ctx: &Context| -> Result<ValidationResult, ModelError> {
                    let user = ctx.bind::<User>()?;
                    Ok(ctx.validate(&user)?)
                },
            )
            .post(
                "/combined",
                |ctx: &Context| -> Result<&'static str, ModelError> {
                    ctx.bind_validate::<User>()?;
                    Ok("ok")
                },
            )
            .get("/nested", || {
                let mut result = ValidationResult::default();
                result.push(ValidationError::new("", "required", "missing"));
                result.extend(
                    ValidationResult::new([ValidationError::new("city", "required", "missing")])
                        .prefixed("address"),
                );
                assert_eq!(result.errors_for("ADDRESS.CITY").count(), 1);
                assert_eq!(result.clone().prefixed("user").errors[0].field, "user");
                assert_eq!(result.clone().prefixed("$").errors, result.errors);
                assert_eq!(result.clone().prefixed("").errors, result.errors);
                result
            }),
    );
    let mut bodies = vec![];
    for path in ["/explicit", "/combined"] {
        let r = browser
            .request(Method::POST, path)
            .header("content-type", "application/json")
            .body(r#"{"name":"","age":12}"#)
            .send()
            .await
            .unwrap();
        r.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        bodies.push(r.body);
    }
    assert_eq!(bodies[0], bodies[1]);
    browser
        .get("/nested")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        ValidationResult::default().into_response().status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn missing_validators_are_explicit_and_permissive_mode_is_opt_in() {
    for (registry, status) in [
        (Validators::new(), StatusCode::INTERNAL_SERVER_ERROR),
        (Validators::new().allow_unregistered(), StatusCode::OK),
    ] {
        let browser = Browser::new(
            Nancy::new("/")
                .validators(registry)
                .post_validated("/", |_: User| "ok"),
        );
        let r = browser
            .request(Method::POST, "/")
            .header("content-type", "application/json")
            .body(r#"{"name":"A","age":18}"#)
            .send()
            .await
            .unwrap();
        r.assert_status(status);
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            assert!(String::from_utf8_lossy(&r.body).contains("missing_validator"));
        }
    }
}

#[tokio::test]
async fn registration_is_checked_replacement_preserves_order_and_clones_are_isolated() {
    struct Bad;
    impl Validator<User> for Bad {
        fn validate(&self, _: &User, _: &ValidationContext) -> ValidationResult {
            unreachable!()
        }
        fn validate_configuration(&self) -> Result<(), ValidationRegistrationError> {
            Err(ValidationRegistrationError("bad".into()))
        }
    }
    struct Panic;
    impl Validator<User> for Panic {
        fn validate(&self, _: &User, _: &ValidationContext) -> ValidationResult {
            unreachable!()
        }
        fn validate_configuration(&self) -> Result<(), ValidationRegistrationError> {
            panic!("private")
        }
    }
    let original = validators();
    assert!(
        original
            .clone()
            .check::<User>("name", |_, _| ValidationResult::default())
            .is_err()
    );
    assert!(original.clone().replace::<User>("absent", Bad).is_err());
    assert!(Validators::new().register::<User>("bad", Bad).is_err());
    assert!(Validators::new().register::<User>("panic", Panic).is_err());
    assert!(
        Validators::new()
            .check::<User>(" ", |_, _| ValidationResult::default())
            .is_err()
    );
    for limit in [0, 65537] {
        assert!(Validators::new().max_errors(limit).is_err());
    }
    for locale in [String::new(), "a".repeat(129)] {
        assert!(Validators::new().default_locale(locale).is_err());
    }
    let replaced = original
        .clone()
        .check::<User>("extra", |_, _| {
            ValidationResult::new([ValidationError::model("last", "last")])
        })
        .unwrap()
        .replace::<User>("name", |_: &User, _: &ValidationContext| {
            ValidationResult::new([ValidationError::new("name", "replacement", "new")])
        })
        .unwrap();
    for (registry, first, last) in [
        (original, "required", "adult"),
        (replaced, "replacement", "last"),
    ] {
        let r = Browser::new(
            Nancy::new("/")
                .validators(registry)
                .get("/", |ctx: &Context| {
                    ctx.validate(&User {
                        name: String::new(),
                        age: 1,
                    })
                    .unwrap()
                }),
        )
        .get("/")
        .send()
        .await
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
        let errors = value["errors"].as_array().unwrap();
        assert_eq!(errors[0]["code"], first);
        assert_eq!(errors.last().unwrap()["code"], last);
    }
}

#[tokio::test]
async fn locales_custom_messages_context_and_bounded_results() {
    let registry = validators()
        .default_locale("fr")
        .unwrap()
        .localize(|locale, error| {
            (error.code == "required").then(|| format!("{locale}: {}", error.message))
        });
    let browser = Browser::new(
        Nancy::new("/")
            .validators(registry)
            .get("/", |ctx: &Context| {
                let user = User {
                    name: String::new(),
                    age: 18,
                };
                if ctx.query.get("explicit").is_some() {
                    ctx.validate_with_locale(&user, "de")
                } else {
                    ctx.validate(&user)
                }
            }),
    );
    for (uri, locale, expected) in [
        ("/", None, "fr"),
        ("/", Some("es"), "es"),
        ("/?explicit=1", Some("es"), "de"),
    ] {
        let mut request = browser.get(uri);
        if let Some(locale) = locale {
            request = request.extension(ValidationLocale(locale.into()));
        }
        let r = request.send().await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(
            value["errors"][0]["message"],
            format!("{expected}: Give your name")
        );
    }
    let registry = validators().max_errors(1).unwrap();
    let r = Browser::new(
        Nancy::new("/")
            .validators(registry)
            .get("/", |ctx: &Context| {
                ctx.validate(&User {
                    name: String::new(),
                    age: 1,
                })
            }),
    )
    .get("/")
    .send()
    .await
    .unwrap();
    r.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    let value: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(value["truncated"], true);
    assert_eq!(value["errors"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn panic_and_recursion_are_bounded_and_do_not_poison_later_requests() {
    for registry in [
        Validators::new()
            .check::<User>("panic", |_, _| panic!("private secret"))
            .unwrap(),
        validators().localize(|_, _| panic!("private secret")),
        Validators::new()
            .check::<User>("recursive", |user, ctx| {
                assert_eq!(
                    ctx.request.validate(user).unwrap_err().code,
                    "cyclic_validation"
                );
                ValidationResult::default()
            })
            .unwrap(),
    ] {
        let browser = Browser::new(Nancy::new("/").validators(registry).get(
            "/",
            |ctx: &Context| {
                ctx.validate(&User {
                    name: String::new(),
                    age: 1,
                })
            },
        ));
        for _ in 0..2 {
            let r = browser.get("/").send().await.unwrap();
            assert!(!String::from_utf8_lossy(&r.body).contains("private secret"));
            assert!([StatusCode::OK, StatusCode::INTERNAL_SERVER_ERROR].contains(&r.status));
        }
    }
}

#[tokio::test]
async fn typed_hook_errors_preserve_reports_and_error_hook_failure_is_terminal() {
    for module in [false, true] {
        for after in [false, true] {
            let pipeline = if after {
                Pipeline::new()
                    .after("validation", |_, _: &mut nancyrx::Response| {
                        Err::<(), _>(invalid())
                    })
                    .unwrap()
            } else {
                Pipeline::new()
                    .before("validation", |_| {
                        Err::<Option<StatusCode>, _>(ModelError::from(invalid()))
                    })
                    .unwrap()
            };
            let mut app = Nancy::new("/").get("/", move || {
                assert!(after, "invalid Before invoked handler");
                "ok"
            });
            app = if module {
                app.module_pipeline(pipeline)
            } else {
                app.global_pipeline(pipeline)
            };
            let r = Browser::new(app).get("/").send().await.unwrap();
            r.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
            assert!(String::from_utf8_lossy(&r.body).contains("address.city"));
        }
    }
    let pipeline = Pipeline::new()
        .after_async("validation", |_, _| async {
            Err::<nancyrx::Response, _>(invalid().with_status(StatusCode::BAD_REQUEST))
        })
        .unwrap();
    Browser::new(Nancy::new("/").get("/", || "ok").global_pipeline(pipeline))
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    for module in [false, true] {
        let pipeline = Pipeline::new()
            .on_error("failure", |_, _| Err::<Option<StatusCode>, _>(invalid()))
            .unwrap();
        let mut app = Nancy::new("/").get("/", invalid);
        app = if module {
            app.module_pipeline(pipeline)
        } else {
            app.global_pipeline(pipeline)
        };
        Browser::new(app)
            .get("/")
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
            .assert_body("");
    }
}
