use nancyrx::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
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
#[tokio::test]
async fn route_security_survives_other_module_settings_and_subpath_https() {
    let module = Nancy::new("/m")
        .get("/private", || "private")
        .get("/public", || "public")
        .authorize_route(Method::GET, "/private", Authorization::authenticated())
        .unwrap()
        .authentication(Authentication::stateless(|_| async { Ok(None) }))
        .require_https_route(
            Method::GET,
            "/private",
            Https::redirect("example.test:8443").unwrap(),
        )
        .unwrap();
    let app = Nancy::new("/")
        .include(module)
        .routing_config(RouteConfiguration {
            application_base: "/app".into(),
            ..Default::default()
        });
    let browser = Browser::new(app);
    browser
        .get("/app/m/private?a=1")
        .send()
        .await
        .unwrap()
        .assert_header("location", "https://example.test:8443/app/m/private?a=1");
    browser
        .get("/app/m/private")
        .secure()
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    browser
        .get("/app/m/public")
        .send()
        .await
        .unwrap()
        .assert_body("public");
    // Scheme text alone does not prove transport security.
    use tower::ServiceExt;
    let request = http::Request::builder()
        .uri("https://localhost/")
        .body(hyper::body::Bytes::new())
        .unwrap();
    let response = Nancy::new("/")
        .get("/", || "bad")
        .global_https(Https::reject())
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    for authority in ["host:99999", "host:bad", "host:"] {
        assert!(Https::redirect(authority).is_err(), "{authority}");
    }
}
#[tokio::test]
async fn authenticated_session_and_cookie_responses_cannot_use_public_cache_or_jsonp() {
    let policy = CachePolicy::new()
        .etag("\"shared\"")
        .unwrap()
        .cache_control("public, max-age=60")
        .unwrap();
    let copy = policy.clone();
    let browser = Browser::new(
        Nancy::new("/")
            .jsonp(true)
            .sessions(Sessions::cookie(crypto()))
            .unwrap()
            .get("/user", move |ctx: &Context| {
                policy.apply(
                    ctx,
                    Json(serde_json::json!({"user":ctx.user().subject()})).into_response(),
                )
            })
            .get("/session", move |ctx: &Context| {
                assert!(ctx.session().is_empty().unwrap());
                copy.apply(ctx, "private".into_response())
            })
            .get("/cookie", || {
                response("cookie")
                    .cookie(&CookieSettings::new("one"), "value", None)
                    .unwrap()
                    .build()
            }),
    );
    let response = browser
        .get("/user?callback=steal")
        .extension(Principal::authenticated("alice"))
        .header("if-none-match", "*")
        .send()
        .await
        .unwrap();
    response
        .assert_status(StatusCode::OK)
        .assert_body("{\"user\":\"alice\"}")
        .assert_header("cache-control", "no-store");
    assert!(!response.headers.contains_key("etag"));
    browser
        .get("/session")
        .header("if-none-match", "*")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK)
        .assert_body("private")
        .assert_header("cache-control", "no-store");
    browser
        .get("/cookie")
        .send()
        .await
        .unwrap()
        .assert_header("cache-control", "no-store");
}

#[tokio::test]
async fn explicit_response_cookies_bypass_conditional_responses_and_jsonp() {
    let policy = CachePolicy::new().etag("\"cookie\"").unwrap();
    let browser = Browser::new(Nancy::new("/").jsonp(true).get("/", move |ctx: &Context| {
        let response = response(Json(serde_json::json!({"private":true})))
            .cookie(&CookieSettings::new("state"), "value", None)
            .unwrap()
            .build()
            .unwrap();
        policy.apply(ctx, response)
    }));
    let response = browser
        .get("/?callback=steal")
        .header("if-none-match", "*")
        .send()
        .await
        .unwrap();
    response
        .assert_status(StatusCode::OK)
        .assert_body("{\"private\":true}")
        .assert_header("cache-control", "no-store");
    assert!(!response.headers.contains_key("etag"));
    assert!(response.headers.contains_key("set-cookie"));
}
#[tokio::test]
async fn configurable_csrf_exemptions_duplicates_and_multipart_are_checked() {
    let mut config = Csrf::new(crypto());
    config.safe_methods.clear();
    let browser = Browser::new(
        Nancy::new("/")
            .csrf(config)
            .unwrap()
            .get("/token", |ctx: &Context| ctx.csrf_token())
            .include(
                Nancy::new("/protected")
                    .validate_csrf()
                    .get("/", || "safe")
                    .post("/", || "changed"),
            ),
    );
    browser
        .get("/protected")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    let page = browser.get("/token").send().await.unwrap();
    let client = page.headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let token = page.text().unwrap();
    browser
        .request(Method::POST, "/protected")
        .header("cookie", client)
        .header("x-csrf-token", token)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    let body = format!(
        "--boundary\r\nContent-Disposition: form-data; name=\"csrf_token\"\r\n\r\n{token}\r\n--boundary--\r\n"
    );
    browser
        .request(Method::POST, "/protected")
        .header("cookie", client)
        .header("content-type", "multipart/form-data; boundary=boundary")
        .body(body)
        .send()
        .await
        .unwrap()
        .assert_body("changed");
}
struct HostKeys {
    key: Arc<KeyMaterial>,
    calls: Arc<AtomicUsize>,
}
impl KeyProvider for HostKeys {
    fn active(&self) -> Result<Arc<KeyMaterial>, ProtectionError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.key.clone())
    }
    fn find(&self, id: &str) -> Result<Option<Arc<KeyMaterial>>, ProtectionError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok((id == self.key.id()).then(|| self.key.clone()))
    }
}
struct Encryption {
    aes: AesGcmEncryption,
    calls: Arc<AtomicUsize>,
}
impl EncryptionProvider for Encryption {
    fn seal(&self, nonce: [u8; 12], aad: &[u8], value: &[u8]) -> Result<Vec<u8>, ProtectionError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.aes.seal(nonce, aad, value)
    }
    fn open(&self, nonce: [u8; 12], aad: &[u8], value: &[u8]) -> Result<Vec<u8>, ProtectionError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.aes.open(nonce, aad, value)
    }
    fn confidential_and_authenticated(&self) -> bool {
        true
    }
}
#[test]
fn host_key_and_encryption_overrides_participate_in_protection() {
    let calls = Arc::new(AtomicUsize::new(0));
    let encryption_calls = Arc::new(AtomicUsize::new(0));
    let key = KeyMaterial::with_providers(
        "host",
        Encryption {
            aes: AesGcmEncryption::new(&[42; 32]).unwrap(),
            calls: encryption_calls.clone(),
        },
        Sha256Hmac::new(&[42; 32]).unwrap(),
    )
    .unwrap();
    let crypto = Cryptography::new(HostKeys {
        key: Arc::new(key),
        calls: calls.clone(),
    })
    .unwrap();
    let protected = crypto.protect("purpose", b"hello").unwrap();
    assert_eq!(crypto.unprotect("purpose", &protected).unwrap(), b"hello");
    assert_eq!(encryption_calls.load(Ordering::SeqCst), 2);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}
#[tokio::test]
async fn forms_module_scope_base_paths_and_disabled_redirects_are_respected() {
    let mut forms = FormsAuthentication::new(crypto(), "/login", |user, _| async move {
        Ok(Some(Principal::authenticated(user)))
    })
    .unwrap();
    forms.redirect = false;
    let no_redirect = Browser::new(
        Nancy::new("/")
            .authentication(forms.authentication().unwrap())
            .requires_authentication()
            .get("/", || "private"),
    );
    no_redirect
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    let forms = FormsAuthentication::new(crypto(), "/login", |user, _| async move {
        Ok(Some(Principal::authenticated(user)))
    })
    .unwrap();
    let app = Nancy::new("/")
        .get("/public", || "public")
        .csrf(Csrf::new(crypto()))
        .unwrap()
        .include(
            Nancy::new("/ui")
                .authentication(forms.authentication().unwrap())
                .get("/token", |ctx: &Context| ctx.csrf_token())
                .post_async("/login", |ctx: Context<'static>| async move {
                    ctx.login("alice", None, ctx.query.get("target")).await
                })
                .get("/private", || "private")
                .authorize_route(Method::GET, "/private", Authorization::authenticated())
                .unwrap(),
        )
        .routing_config(RouteConfiguration {
            application_base: "/app".into(),
            ..Default::default()
        });
    let browser = Browser::new(app);
    browser
        .get("/app/ui/private")
        .send()
        .await
        .unwrap()
        .assert_header("location", "/app/login?returnUrl=%2Fapp%2Fui%2Fprivate");
    browser
        .get("/app/public")
        .send()
        .await
        .unwrap()
        .assert_body("public");
    let page = browser.get("/app/ui/token").send().await.unwrap();
    let client = page.headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let token = page.text().unwrap();
    browser
        .request(Method::POST, "/app/ui/login")
        .query("target", "/outside")
        .header("cookie", client)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    let response = browser
        .request(Method::POST, "/app/ui/login")
        .header("cookie", client)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap();
    response.assert_status(StatusCode::OK);
    assert!(
        !response.headers["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age")
    );
}
#[test]
fn absolute_cookie_expiration_partitioning_and_deletion_keep_scope() {
    let mut settings = CookieSettings::new("__Host-example");
    settings.partitioned = true;
    settings.same_site = SameSite::None;
    settings.expires = Some(0);
    let header = settings.header("x", None).unwrap();
    let header = header.to_str().unwrap();
    assert!(header.contains("Partitioned"));
    assert!(header.contains("Expires=Thu, 01 Jan 1970 00:00:00 GMT"));
    let deleted = settings.deletion().unwrap();
    assert!(deleted.to_str().unwrap().contains("Max-Age=0"));
    settings.secure = false;
    assert!(settings.validate().is_err());
}
