#![cfg(feature = "testing")]
use nancyrx::{
    Browser, BrowserError, BrowserFixture, Context, CookieSettings, Method, ModuleCatalog, Nancy,
    Principal, StatusCode, Views, response,
};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicUsize, Ordering},
};

fn redirect(target: &str, status: StatusCode) -> nancyrx::Response {
    response("")
        .status(status.as_u16())
        .header("location", target)
        .build()
        .unwrap()
}
#[tokio::test]
async fn cookie_jars_scope_domains_paths_secure_and_expiry_and_keep_clients_independent() {
    let app = Nancy::new("/")
        .get("/set", |ctx: &Context| {
            for (name, path, domain, secure) in [
                ("host", "/", None, false),
                ("path", "/private", None, false),
                ("domain", "/", Some("example.test"), false),
                ("secure", "/", None, true),
                ("supercookie", "/", Some("test"), false),
                ("foreign", "/", Some("other.test"), false),
            ] {
                let mut cookie = CookieSettings::new(name);
                cookie.path = path.into();
                cookie.domain = domain.map(str::to_owned);
                cookie.secure = secure;
                ctx.set_cookie(&cookie, "yes", None).unwrap();
            }
            let mut result = response("set").build().unwrap();
            result.headers_mut().append(
                "set-cookie",
                "__Host-invalid=yes; Secure; Path=/private".parse().unwrap(),
            );
            result
        })
        .get("/delete", |ctx: &Context| {
            let mut cookie = CookieSettings::new("host");
            cookie.secure = false;
            ctx.delete_cookie(&cookie).unwrap();
            "deleted"
        })
        .get("/private", |ctx: &Context| {
            ctx.header("cookie").unwrap_or("").to_owned()
        })
        .get("/read", |ctx: &Context| {
            ctx.header("cookie").unwrap_or("").to_owned()
        });
    let browser = Browser::new(app.clone())
        .origin("https://api.example.test")
        .unwrap()
        .with_cookies();
    browser.get("/set").send().await.unwrap();
    let result = browser.get("/private").send().await.unwrap();
    let cookies = result.text().unwrap();
    for expected in ["host=yes", "path=yes", "domain=yes", "secure=yes"] {
        assert!(cookies.contains(expected), "{cookies}");
    }
    for forbidden in ["supercookie", "foreign", "__Host-invalid"] {
        assert!(!cookies.contains(forbidden), "{cookies}");
    }
    let result = browser
        .clone()
        .origin("http://api.example.test")
        .unwrap()
        .get("/read")
        .send()
        .await
        .unwrap();
    assert!(!result.text().unwrap().contains("secure=yes"));
    assert!(!result.text().unwrap().contains("path=yes"));
    browser
        .clone()
        .origin("https://www.example.test")
        .unwrap()
        .get("/read")
        .send()
        .await
        .unwrap()
        .assert_body("domain=yes");
    Browser::new(app)
        .origin("https://api.example.test")
        .unwrap()
        .with_cookies()
        .get("/read")
        .send()
        .await
        .unwrap()
        .assert_body("");
    browser.get("/delete").send().await.unwrap();
    assert!(
        !browser
            .get("/read")
            .send()
            .await
            .unwrap()
            .text()
            .unwrap()
            .contains("host=yes")
    );
    browser.clear_cookies();
    browser.get("/read").send().await.unwrap().assert_body("");
}
#[tokio::test]
async fn redirects_resolve_relative_locations_and_apply_browser_method_rules() {
    let app = Nancy::new("/")
        .post("/start/a", || redirect("../finish", StatusCode::SEE_OTHER))
        .get("/finish", |ctx: &Context| {
            assert!(ctx.body().is_empty());
            assert!(ctx.header("content-type").is_none());
            "get"
        })
        .post("/preserve", || {
            redirect("/echo", StatusCode::TEMPORARY_REDIRECT)
        })
        .post("/echo", |ctx: &Context| ctx.body().clone())
        .get("/loop", || redirect("/loop", StatusCode::FOUND));
    let browser = Browser::new(app).follow_redirects(3).unwrap();
    browser
        .request(Method::POST, "/start/a")
        .header("content-type", "text/plain")
        .body("discard")
        .send()
        .await
        .unwrap()
        .assert_body("get");
    browser
        .request(Method::POST, "/preserve")
        .body("retained")
        .send()
        .await
        .unwrap()
        .assert_body("retained");
    assert!(matches!(
        browser.get("/loop").send().await,
        Err(BrowserError::Input("redirect limit exceeded"))
    ));
    assert!(Browser::new(()).follow_redirects(0).is_err());
    assert!(Browser::new(()).follow_redirects(33).is_err());
    assert!(
        Browser::new(())
            .origin("https://user:secret@example.test")
            .is_err()
    );
}
#[tokio::test]
async fn cross_origin_redirects_are_explicit_and_never_forward_credentials_or_host_cookies() {
    let app = Nancy::new("/")
        .get("/start", |ctx: &Context| {
            let mut cookie = CookieSettings::new("private");
            cookie.secure = false;
            ctx.set_cookie(&cookie, "secret", None).unwrap();
            redirect("https://other.test/finish", StatusCode::FOUND)
        })
        .get("/finish", |ctx: &Context| {
            assert!(ctx.header("authorization").is_none());
            assert!(ctx.header("proxy-authorization").is_none());
            assert!(ctx.header("cookie").is_none());
            assert!(ctx.header("host").is_none());
            "safe"
        });
    let browser = Browser::new(app)
        .origin("https://origin.test")
        .unwrap()
        .with_cookies()
        .follow_redirects(2)
        .unwrap();
    assert!(matches!(
        browser.get("/start").send().await,
        Err(BrowserError::Input("cross-origin redirect denied"))
    ));
    browser
        .allow_external_redirects()
        .get("/start")
        .header("authorization", "Bearer secret")
        .header("proxy-authorization", "Basic secret")
        .header("host", "origin.test")
        .cookie("manual", "secret")
        .send()
        .await
        .unwrap()
        .assert_body("safe");
}
#[tokio::test]
async fn html_view_model_and_module_observations_are_explicit_and_do_not_change_production_output()
{
    let views = Views::new()
        .template(
            "Card.html",
            "<h1>{{ name }}</h1><input name=\"csrf\" value=\"{{ value }}\">",
        )
        .unwrap();
    let app = ModuleCatalog::new()
        .register("cards", || {
            Nancy::new("/cards")
                .get("/", |ctx: &Context| {
                    ctx.view(
                        "Card.html",
                        serde_json::json!({"name":"Nancy","value":"<&"}),
                    )
                })
                .route_name("card")
        })
        .build()
        .views(views);
    let plain = Browser::new(app.clone())
        .get("/cards")
        .send()
        .await
        .unwrap();
    assert!(plain.inspection().is_none());
    let result = Browser::new(app)
        .inspect()
        .get("/cards")
        .send()
        .await
        .unwrap();
    result
        .assert_view("Card.html")
        .assert_model(&serde_json::json!({"name":"Nancy","value":"<&"}))
        .assert_module("cards", "/cards")
        .assert_selector("h1", 1)
        .assert_selector_text("h1", "Nancy");
    assert_eq!(
        result.inspection().unwrap().route_name.as_deref(),
        Some("card")
    );
    assert_eq!(
        result
            .html()
            .unwrap()
            .attribute("input[name=csrf]", "value")
            .unwrap()
            .as_deref(),
        Some("<&")
    );
    assert!(result.html().unwrap().count("[").is_err());
    assert_eq!(result.body, plain.body);
    assert_eq!(result.headers, plain.headers);
}
struct Witness(Arc<AtomicUsize>);
impl Drop for Witness {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
#[derive(serde::Serialize)]
struct Model {
    value: u32,
    #[serde(skip)]
    _lease: Arc<Witness>,
}
#[tokio::test]
async fn inspection_does_not_retain_typed_models_and_isolated_requests_keep_their_own_values() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let weak: Arc<Mutex<Vec<Weak<Witness>>>> = Arc::default();
    let count = dropped.clone();
    let references = weak.clone();
    let app = Nancy::new("/")
        .views(Views::new().template("Value.html", "{{ value }}").unwrap())
        .get("/{value}", move |ctx: &Context| {
            let lease = Arc::new(Witness(count.clone()));
            references.lock().unwrap().push(Arc::downgrade(&lease));
            ctx.view(
                "Value.html",
                Model {
                    value: ctx.params.parse::<u32>("value").unwrap().unwrap(),
                    _lease: lease,
                },
            )
        });
    let browser = Browser::new(app).inspect();
    let futures = (0..8).map(|n| browser.get(&format!("/{n}")).send());
    for (n, response) in futures_util::future::join_all(futures)
        .await
        .into_iter()
        .enumerate()
    {
        response
            .unwrap()
            .assert_model(&serde_json::json!({"value":n}));
    }
    assert_eq!(dropped.load(Ordering::SeqCst), 8);
    assert!(weak.lock().unwrap().iter().all(|w| w.upgrade().is_none()));
}
#[tokio::test]
async fn reusable_fixtures_override_host_identity_and_localization_inputs_without_leaking_between_clients()
 {
    #[derive(Clone)]
    struct HostLabel(&'static str);
    let fixture = BrowserFixture::new()
        .extension(Principal::authenticated("operator"))
        .extension(HostLabel("fixture"))
        .header("accept-language", "fr-FR")
        .unwrap()
        .origin("https://test.example")
        .unwrap();
    let app = Nancy::new("/")
        .requires_authentication()
        .get("/", |ctx: &Context| {
            format!(
                "{}|{}|{}|{}",
                ctx.user().subject().unwrap(),
                ctx.extension::<HostLabel>().unwrap().0,
                ctx.header("accept-language").unwrap(),
                ctx.uri().host().unwrap()
            )
        });
    let browser = Browser::new(app.clone()).fixture(&fixture);
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("operator|fixture|fr-FR|test.example");
    browser
        .get("/")
        .extension(HostLabel("request"))
        .header("accept-language", "en")
        .send()
        .await
        .unwrap()
        .assert_body("operator|request|en|test.example");
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    assert!(BrowserFixture::new().header("bad name", "x").is_err());
}
