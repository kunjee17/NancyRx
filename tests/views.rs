use nancyrx::{
    Browser, Context, Nancy, RequestError, StatusCode, ViewEngine, ViewModel,
    ViewRegistrationError, ViewRenderContext, ViewSource, ViewTemplate, Views, negotiate,
};
use serde::Serialize;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
struct Custom {
    initialized: Arc<AtomicUsize>,
    compiled: Arc<AtomicUsize>,
}
impl ViewEngine for Custom {
    fn extensions(&self) -> Vec<String> {
        vec!["custom".into()]
    }
    fn initialize(&self) -> Result<(), ViewRegistrationError> {
        self.initialized.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn compile(&self, source: &ViewSource) -> Result<Arc<dyn ViewTemplate>, RequestError> {
        self.compiled.fetch_add(1, Ordering::SeqCst);
        let source = source.source.clone();
        Ok(Arc::new(move |context: &ViewRenderContext| {
            Ok(format!(
                "{}:{}",
                source,
                context.model.value()["name"].as_str().unwrap_or("unknown")
            ))
        }))
    }
}
#[tokio::test]
async fn custom_engine_initializes_once_compiles_once_and_serves_explicit_and_negotiated_views() {
    let initialized = Arc::new(AtomicUsize::new(0));
    let compiled = Arc::new(AtomicUsize::new(0));
    let views = Views::new()
        .engine(
            "custom",
            Custom {
                initialized: initialized.clone(),
                compiled: compiled.clone(),
            },
        )
        .unwrap()
        .template("Home.custom", "custom")
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .views(views)
            .get("/explicit", |ctx: &Context| {
                ctx.view(
                    "Home.custom",
                    json!({"name":ctx.query.get("name").unwrap_or("A")}),
                )
            })
            .get("/negotiated", || {
                negotiate(json!({"name":"B"})).view("Home.custom")
            }),
    );
    browser
        .get("/explicit")
        .send()
        .await
        .unwrap()
        .assert_body("custom:A");
    browser
        .get("/negotiated")
        .header("accept", "text/html")
        .send()
        .await
        .unwrap()
        .assert_body("custom:B");
    let a = browser.get("/explicit").query("name", "first");
    let b = browser.get("/explicit").query("name", "second");
    let (a, b) = tokio::join!(a.send(), b.send());
    a.unwrap().assert_body("custom:first");
    b.unwrap().assert_body("custom:second");
    assert_eq!(initialized.load(Ordering::SeqCst), 1);
    assert_eq!(compiled.load(Ordering::SeqCst), 1);
}
#[derive(Serialize)]
struct CustomerModel {
    name: String,
}
#[tokio::test]
async fn all_default_view_locations_and_model_name_inference_work() {
    for location in [
        "views/orders/Orders/Hello.html",
        "orders/Orders/Hello.html",
        "views/orders/Hello.html",
        "orders/Hello.html",
        "views/Orders/Hello.html",
        "Orders/Hello.html",
        "views/Hello.html",
        "Hello.html",
        "Views/Hello.html",
    ] {
        let views = Views::new().template(location, "{{ Model.name }}").unwrap();
        let module = Nancy::new("/orders")
            .named("Orders")
            .get("/", |ctx: &Context| {
                ctx.view("Hello", json!({"name":"Nancy"}))
            });
        Browser::new(Nancy::new("/").views(views).include(module))
            .get("/orders")
            .send()
            .await
            .unwrap()
            .assert_body("Nancy");
    }
    let views = Views::new()
        .template("Customer.html", "{{ Model.name }}")
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .views(views)
            .get("/explicit", |ctx: &Context| {
                ctx.view_model(CustomerModel {
                    name: "explicit".into(),
                })
            })
            .get("/negotiated", || {
                negotiate(CustomerModel {
                    name: "negotiated".into(),
                })
            }),
    );
    browser
        .get("/explicit")
        .send()
        .await
        .unwrap()
        .assert_body("explicit");
    browser
        .get("/negotiated")
        .send()
        .await
        .unwrap()
        .assert_body("negotiated");
}
#[tokio::test]
async fn lookup_priority_explicit_extensions_ambiguity_and_failures_are_deterministic() {
    let views = Views::new()
        .template("views/Hello.html", "views")
        .unwrap()
        .template("Hello.html", "root")
        .unwrap()
        .template("Hello.jinja", "other")
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .views(views)
            .get("/priority", |ctx: &Context| ctx.view("Hello", json!({})))
            .get("/explicit", |ctx: &Context| {
                ctx.view("Hello.jinja", json!({}))
            })
            .get("/missing", |ctx: &Context| ctx.view("Missing", json!({})))
            .get("/unsupported", |ctx: &Context| {
                ctx.view("Other.unknown", json!({}))
            }),
    );
    browser
        .get("/priority")
        .send()
        .await
        .unwrap()
        .assert_body("views");
    browser
        .get("/explicit")
        .send()
        .await
        .unwrap()
        .assert_body("other");
    for path in ["/missing", "/unsupported"] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
            .assert_body("");
    }
    let views = Views::new()
        .template("Hello.html", "one")
        .unwrap()
        .template("Hello.jinja", "two")
        .unwrap();
    Browser::new(Nancy::new("/").views(views).get("/", || {
        negotiate(CustomerModel { name: "X".into() }).view("Hello")
    }))
    .get("/")
    .header("accept", "text/html")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::INTERNAL_SERVER_ERROR);
}
#[tokio::test]
async fn cloned_applications_do_not_share_models_cultures_or_source_overrides() {
    let original = Views::new()
        .template("Home.html", "{{Model.name}}")
        .unwrap();
    let localized = original
        .clone()
        .template("Home-fr.html", "Bonjour {{Model.name}}")
        .unwrap();
    for (views, locale, body) in [
        (original, "en", "Nancy"),
        (localized.clone(), "fr", "Bonjour Nancy"),
        (localized, "en", "Nancy"),
    ] {
        Browser::new(Nancy::new("/").views(views).get("/", |ctx: &Context| {
            ctx.view("Home", json!({"name":"Nancy"}))
        }))
        .get("/")
        .extension(nancyrx::ValidationLocale(locale.into()))
        .send()
        .await
        .unwrap()
        .assert_body(body);
    }
}
#[tokio::test]
async fn engine_initialization_compile_and_render_failures_are_safe() {
    struct Bad;
    impl ViewEngine for Bad {
        fn extensions(&self) -> Vec<String> {
            vec!["bad".into()]
        }
        fn initialize(&self) -> Result<(), ViewRegistrationError> {
            Err(ViewRegistrationError("unavailable".into()))
        }
        fn compile(&self, _: &ViewSource) -> Result<Arc<dyn ViewTemplate>, RequestError> {
            unreachable!()
        }
    }
    assert!(Views::new().engine("bad", Bad).is_err());
    assert!(Views::new().template("../outside.html", "x").is_err());
    assert!(
        Views::new()
            .template("A.html", "one")
            .unwrap()
            .template("A.html", "two")
            .is_err()
    );
    let views = Views::new()
        .template("Bad.html", "{% if %}")
        .unwrap()
        .precompiled(
            "Panic.html",
            |_: &ViewRenderContext| -> Result<String, RequestError> { panic!("template secret") },
        )
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .views(views)
            .get("/bad", |ctx: &Context| ctx.view("Bad.html", json!({})))
            .get("/panic", |ctx: &Context| ctx.view("Panic.html", json!({}))),
    );
    for path in ["/bad", "/panic"] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
            .assert_body("");
    }
}
#[test]
fn typed_view_models_preserve_original_types() {
    let model = ViewModel::new(CustomerModel {
        name: "typed".into(),
    })
    .unwrap();
    assert_eq!(model.typed::<CustomerModel>().unwrap().name, "typed");
    assert!(model.typed::<String>().is_none());
    assert!(ViewModel::from_value(json!(1)).typed::<u8>().is_none());
}

#[test]
fn view_registration_rejects_ambiguous_or_invalid_configuration() {
    use nancyrx::{JinjaEngine, ViewLimits};
    for path in [
        "",
        "../A.html",
        "a//b.html",
        "a\\b.html",
        "C:/A.html",
        "__nancyrx_entry__/A.html",
    ] {
        assert!(Views::new().template(path, "x").is_err());
    }
    assert!(
        Views::new()
            .limits(ViewLimits {
                max_depth: 0,
                ..Default::default()
            })
            .is_err()
    );
    assert!(
        Views::new()
            .limits(ViewLimits {
                max_depth: 65,
                ..Default::default()
            })
            .is_err()
    );
    assert!(
        Views::new()
            .limits(ViewLimits {
                max_source_bytes: 1,
                ..Default::default()
            })
            .unwrap()
            .template("A.html", "too big")
            .is_err()
    );
    assert!(
        Views::new()
            .engine("jinja", JinjaEngine::default())
            .is_err()
    );
    assert!(
        Views::new()
            .replace_engine("absent", JinjaEngine::default())
            .is_err()
    );
    assert!(
        Views::new()
            .engine(
                "empty",
                JinjaEngine::default().extensions(Vec::<String>::new())
            )
            .is_err()
    );
    assert!(
        Views::new()
            .engine(
                "invalid",
                JinjaEngine::default().extensions(["bad.extension"])
            )
            .is_err()
    );
    assert!(
        Views::new()
            .precompiled("A.html", |_: &ViewRenderContext| Ok("x".into()))
            .unwrap()
            .template("A.html", "duplicate")
            .is_err()
    );
    assert!(
        Views::new()
            .template("A.html", "x")
            .unwrap()
            .precompiled("A.html", |_: &ViewRenderContext| Ok("duplicate".into()))
            .is_err()
    );
    assert!(Views::new().helper("", |_, _, _| Ok("x".into())).is_err());
    assert!(
        Views::new()
            .helper("a", |_, _, _| Ok("x".into()))
            .unwrap()
            .helper("a", |_, _, _| Ok("x".into()))
            .is_err()
    );
    assert!(
        Views::new()
            .transform("", |_, _, _| Ok("x".into()))
            .is_err()
    );
    assert!(
        Views::new()
            .transform("a", |_, _, _| Ok("x".into()))
            .unwrap()
            .transform("a", |_, _, _| Ok("x".into()))
            .is_err()
    );
}
#[tokio::test]
async fn ambiguous_engines_and_compile_panics_reach_safe_render_errors() {
    struct Panics;
    impl ViewEngine for Panics {
        fn extensions(&self) -> Vec<String> {
            vec!["panic".into()]
        }
        fn compile(&self, _: &ViewSource) -> Result<Arc<dyn ViewTemplate>, RequestError> {
            panic!("private compiler detail")
        }
    }
    for (views, path) in [
        (
            Views::new()
                .engine("panic", Panics)
                .unwrap()
                .template("Home.panic", "x")
                .unwrap(),
            "Home.panic",
        ),
        (
            Views::new()
                .engine("duplicate", nancyrx::JinjaEngine::default())
                .unwrap()
                .template("Home.html", "x")
                .unwrap(),
            "Home.html",
        ),
    ] {
        Browser::new(
            Nancy::new("/")
                .views(views)
                .get("/", move |ctx: &Context| ctx.view(path, json!({}))),
        )
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
    }
}

#[tokio::test]
async fn compiled_typed_models_fail_safely_on_mismatch_and_share_render_transforms() {
    let views = Views::new()
        .precompiled_typed::<CustomerModel>("Customer.html", |person, _| {
            Ok(format!("Hello {}", person.name))
        })
        .unwrap()
        .transform("suffix", |output, _, _| Ok(format!("{output}!")))
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .views(views)
            .get("/", |ctx: &Context| {
                ctx.view_model(CustomerModel {
                    name: "Nancy".into(),
                })
            })
            .get("/wrong", |ctx: &Context| {
                ctx.view("Customer", json!({"name":"wrong"}))
            }),
    );
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("Hello Nancy!");
    browser
        .get("/wrong")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
}
