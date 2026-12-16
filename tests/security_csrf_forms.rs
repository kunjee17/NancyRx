use nancyrx::*;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
fn crypto() -> Cryptography {
    Cryptography::new(
        KeyRing::new(
            "key",
            [KeyMaterial::new("key", KeyBytes::from_slice(&[42; 64]).unwrap()).unwrap()],
        )
        .unwrap(),
    )
    .unwrap()
}
fn cookie(response: &BrowserResponse, name: &str) -> String {
    response
        .headers
        .get_all("set-cookie")
        .iter()
        .find(|v| v.to_str().unwrap().starts_with(&format!("{name}=")))
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .into()
}
fn csrf_app(config: Csrf) -> Nancy {
    Nancy::new("/")
        .csrf(config)
        .unwrap()
        .get("/token", |ctx: &Context| ctx.csrf_token())
        .include(
            Nancy::new("/protected")
                .validate_csrf()
                .get("/", || "safe")
                .post("/", || "changed")
                .put("/", || "changed"),
        )
}
#[tokio::test]
async fn csrf_requires_matching_client_token_and_identity_for_unsafe_methods() {
    let browser = Browser::new(csrf_app(Csrf::new(crypto())));
    let a = browser.get("/token").send().await.unwrap();
    let b = browser.get("/token").send().await.unwrap();
    let client_a = cookie(&a, "_nrx_csrf");
    let client_b = cookie(&b, "_nrx_csrf");
    assert_ne!(a.body, b.body);
    assert_ne!(client_a, client_b);
    browser
        .request(Method::POST, "/protected")
        .header("cookie", &client_a)
        .header("x-csrf-token", a.text().unwrap())
        .send()
        .await
        .unwrap()
        .assert_body("changed");
    for client in ["", client_b.as_str()] {
        browser
            .request(Method::POST, "/protected")
            .header("cookie", client)
            .header("x-csrf-token", a.text().unwrap())
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::FORBIDDEN);
    }
    browser
        .request(Method::POST, "/protected")
        .header("cookie", &client_a)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    browser
        .request(Method::POST, "/protected")
        .header("cookie", &client_a)
        .header("x-csrf-token", "tampered")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    browser
        .request(Method::POST, "/protected")
        .header("cookie", &client_a)
        .header("x-csrf-token", a.text().unwrap())
        .extension(Principal::authenticated("other"))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    browser
        .get("/protected")
        .send()
        .await
        .unwrap()
        .assert_body("safe");
    browser
        .request(Method::HEAD, "/protected")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK)
        .assert_body("");
    browser
        .request(Method::OPTIONS, "/protected")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK);
}
#[tokio::test]
async fn csrf_accepts_forms_rejects_ambiguity_expires_and_runs_custom_policy() {
    let clock = Arc::new(AtomicU64::new(100));
    let copy = clock.clone();
    let config = Csrf::new(crypto()).validator(|ctx| {
        if ctx.header("x-allowed") == Some("yes") {
            Ok(())
        } else {
            Err(SecurityError("denied"))
        }
    });
    let browser =
        Browser::new(csrf_app(config).security_clock(move || copy.load(Ordering::SeqCst)));
    let page = browser.get("/token").send().await.unwrap();
    let client = cookie(&page, "_nrx_csrf");
    let token = page.text().unwrap();
    let form = format!("csrf_token={token}");
    browser
        .request(Method::POST, "/protected")
        .header("cookie", &client)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-allowed", "yes")
        .body(form.clone())
        .send()
        .await
        .unwrap()
        .assert_body("changed");
    for (body, header) in [
        (form.clone(), Some("other")),
        (format!("{form}&{form}"), None),
        ("".into(), None),
    ] {
        let request = browser
            .request(Method::POST, "/protected")
            .header("cookie", &client)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body);
        let request = if let Some(value) = header {
            request.header("x-csrf-token", value)
        } else {
            request
        };
        request
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::FORBIDDEN);
    }
    browser
        .request(Method::POST, "/protected")
        .header("cookie", &client)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    clock.store(4000, Ordering::SeqCst);
    browser
        .request(Method::POST, "/protected")
        .header("cookie", &client)
        .header("x-csrf-token", token)
        .header("x-allowed", "yes")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
}
#[tokio::test]
async fn cached_view_programs_render_fresh_csrf_tokens_for_each_request() {
    let views = Views::new()
        .template("form.html", "<form>{{ anti_forgery() }}</form>")
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .csrf(Csrf::new(crypto()))
            .unwrap()
            .views(views)
            .get("/", |ctx: &Context| {
                ctx.view("form.html", serde_json::json!({}))
            }),
    );
    let a = browser.get("/").send().await.unwrap();
    let b = browser.get("/").send().await.unwrap();
    a.assert_status(StatusCode::OK)
        .assert_header("cache-control", "no-store");
    assert!(
        a.text()
            .unwrap()
            .contains("<input type=\"hidden\" name=\"csrf_token\" value=\"")
    );
    assert!(!a.text().unwrap().contains("&lt;input"));
    assert_ne!(a.body, b.body);
    assert_ne!(cookie(&a, "_nrx_csrf"), cookie(&b, "_nrx_csrf"));
}
fn forms_app() -> Nancy {
    let forms = FormsAuthentication::new(crypto(), "/login", |user, _| async move {
        if user == "failure" {
            return Err(SecurityError("private lookup failure"));
        }
        Ok((user == "alice").then(|| Principal::authenticated(user)))
    })
    .unwrap();
    Nancy::new("/")
        .csrf(Csrf::new(crypto()))
        .unwrap()
        .global_authentication(forms.authentication().unwrap())
        .get("/token", |ctx: &Context| ctx.csrf_token())
        .post_async("/login", |ctx: Context<'static>| async move {
            ctx.login(
                ctx.query.get("user").unwrap_or("alice"),
                ctx.query.parse("remember").unwrap(),
                ctx.query.get("target"),
            )
            .await
        })
        .post_async("/logout", |ctx: Context<'static>| async move {
            ctx.logout(ctx.query.get("target")).await
        })
        .include(
            Nancy::new("/ui")
                .requires_authentication()
                .get("/", |ctx: &Context| {
                    ctx.user().subject().unwrap().to_owned()
                }),
        )
        .include(
            Nancy::new("/api")
                .authentication(
                    BasicAuthentication::new("api", |_, _| Ok(None))
                        .unwrap()
                        .authentication(),
                )
                .requires_authentication()
                .get("/", || "api"),
        )
}
#[tokio::test]
async fn forms_login_protects_cookies_loads_users_redirects_and_logs_out() {
    let browser = Browser::new(forms_app());
    browser
        .get("/ui?hello=world")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FOUND)
        .assert_header("location", "/login?returnUrl=%2Fui%3Fhello%3Dworld");
    browser
        .get("/ui")
        .header("x-requested-with", "XMLHttpRequest")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    browser
        .get("/api")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED)
        .assert_header("www-authenticate", "Basic realm=\"api\", charset=\"UTF-8\"");
    let page = browser.get("/token").send().await.unwrap();
    let client = cookie(&page, "_nrx_csrf");
    let token = page.text().unwrap();
    let login = browser
        .request(Method::POST, "/login")
        .query("target", "/ui")
        .query("remember", "120")
        .header("cookie", &client)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap();
    login
        .assert_status(StatusCode::FOUND)
        .assert_header("location", "/ui");
    let auth = cookie(&login, "_nrx_auth");
    assert!(!auth.contains("alice"));
    assert!(
        login.headers["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=120")
    );
    browser
        .get("/ui")
        .header("cookie", &auth)
        .send()
        .await
        .unwrap()
        .assert_body("alice");
    let combined = format!("{client}; {auth}");
    // Login changes identity: a new token must be issued for logout.
    browser
        .request(Method::POST, "/logout")
        .header("cookie", &combined)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    let page = browser
        .get("/token")
        .header("cookie", &combined)
        .send()
        .await
        .unwrap();
    let logout = browser
        .request(Method::POST, "/logout")
        .header("cookie", &combined)
        .header("x-csrf-token", page.text().unwrap())
        .send()
        .await
        .unwrap();
    logout.assert_status(StatusCode::OK);
    assert!(
        logout.headers["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
}
#[tokio::test]
async fn forms_rejects_csrf_and_open_redirects_and_sanitizes_lookup_failures() {
    let browser = Browser::new(forms_app());
    browser
        .request(Method::POST, "/login")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    let page = browser.get("/token").send().await.unwrap();
    let client = cookie(&page, "_nrx_csrf");
    let token = page.text().unwrap();
    for target in [
        "https://evil.test",
        "//evil.test",
        "/%2fexample.test",
        "/%252fexample.test",
        "/\\evil",
        "/a/../b",
        "/%0d%0aInjected",
    ] {
        let response = browser
            .request(Method::POST, "/login")
            .query("target", target)
            .header("cookie", &client)
            .header("x-csrf-token", token)
            .send()
            .await
            .unwrap();
        response.assert_status(StatusCode::BAD_REQUEST);
        assert!(!response.headers.contains_key("set-cookie"));
    }
    let login = browser
        .request(Method::POST, "/login")
        .query("user", "failure")
        .header("cookie", &client)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap();
    let auth = cookie(&login, "_nrx_auth");
    browser
        .get("/ui")
        .header("cookie", &auth)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
    browser
        .get("/ui")
        .header("cookie", "_nrx_auth=bad")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FOUND);
}
#[tokio::test]
async fn forms_ajax_nonredirect_expiry_and_unknown_user_are_defined() {
    let clock = Arc::new(AtomicU64::new(100));
    let copy = clock.clone();
    let browser = Browser::new(forms_app().security_clock(move || copy.load(Ordering::SeqCst)));
    let page = browser.get("/token").send().await.unwrap();
    let client = cookie(&page, "_nrx_csrf");
    let token = page.text().unwrap();
    let login = browser
        .request(Method::POST, "/login")
        .query("target", "/ui")
        .query("remember", "1")
        .header("cookie", &client)
        .header("x-csrf-token", token)
        .header("x-requested-with", "XMLHttpRequest")
        .send()
        .await
        .unwrap();
    login.assert_status(StatusCode::OK);
    assert!(!login.headers.contains_key("location"));
    let auth = cookie(&login, "_nrx_auth");
    clock.store(102, Ordering::SeqCst);
    browser
        .get("/ui")
        .header("cookie", &auth)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FOUND);
    let unknown = browser
        .request(Method::POST, "/login")
        .query("user", "unknown")
        .header("cookie", &client)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap();
    unknown.assert_status(StatusCode::OK);
    let auth = cookie(&unknown, "_nrx_auth");
    browser
        .get("/ui")
        .header("cookie", &auth)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FOUND);
}
