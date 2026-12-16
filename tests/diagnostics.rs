#![cfg(all(feature = "diagnostics", feature = "testing"))]
use nancyrx::*;
use serde::Deserialize;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};
type Client = Browser<DiagnosticsService>;
const PASSWORD: &str = "an operator password with enough entropy";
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
fn configured() -> Diagnostics {
    Diagnostics::new(crypto())
        .enabled(true)
        .allow_http()
        .password(PASSWORD)
        .unwrap()
}
fn client(service: DiagnosticsService) -> Client {
    Browser::new(service).with_cookies()
}
async fn token(browser: &Client, path: &str) -> String {
    let response = browser.get(path).send().await.unwrap();
    assert_eq!(response.status, StatusCode::OK, "GET {path}: {response:?}");
    response
        .html()
        .unwrap()
        .attribute("input[name=csrf_token]", "value")
        .unwrap()
        .expect("CSRF token")
}
async fn login(browser: &Client, base: &str, password: &str) -> BrowserResponse {
    let csrf = token(browser, &format!("{base}/login")).await;
    browser
        .request(Method::POST, &format!("{base}/login"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(format!(
            "password={}&csrf_token={}",
            encode_component(password),
            encode_component(&csrf)
        ))
        .send()
        .await
        .unwrap()
}
fn auth_cookie(response: &BrowserResponse) -> String {
    response
        .headers
        .get_all("set-cookie")
        .iter()
        .find_map(|header| {
            let header = header.to_str().unwrap();
            header
                .starts_with("__ncd=")
                .then(|| header.split(';').next().unwrap().to_owned())
        })
        .unwrap()
}
#[tokio::test]
async fn disabled_unconfigured_and_authenticated_dashboard_states_are_explicit() {
    let app = Nancy::new("/").get("/", || "application");
    let disabled = app.clone().diagnostics(Diagnostics::new(crypto())).unwrap();
    let browser = client(disabled);
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("application");
    browser
        .get("/_Nancy")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    let unconfigured = client(
        app.clone()
            .diagnostics(Diagnostics::new(crypto()).enabled(true))
            .unwrap(),
    );
    unconfigured
        .get("/_Nancy/api/information")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::SERVICE_UNAVAILABLE)
        .assert_body("");
    let service = app.diagnostics(configured()).unwrap();
    let switch = service.clone();
    let browser = client(service);
    browser
        .get("/_Nancy")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::SEE_OTHER)
        .assert_header("location", "/_Nancy/login");
    browser
        .get("/_Nancy/api/information")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    browser
        .get("/_Nancy/api/information")
        .extension(Principal::authenticated("diagnostics-operator"))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    login(&browser, "/_Nancy", "wrong-password")
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    login(&browser, "/_Nancy", PASSWORD)
        .await
        .assert_status(StatusCode::SEE_OTHER);
    for path in [
        "/_Nancy",
        "/_Nancy/information",
        "/_Nancy/configuration",
        "/_Nancy/traces",
        "/_Nancy/commands",
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::OK)
            .assert_header("cache-control", "no-store");
    }
    switch.set_enabled(false);
    browser
        .get("/_Nancy")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    switch.set_enabled(true);
    browser
        .get("/_Nancy")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK);
}
#[tokio::test]
async fn operator_sessions_slide_expire_revoke_and_do_not_share_application_identity() {
    let now = Arc::new(AtomicU64::new(100));
    let clock = now.clone();
    let service = Nancy::new("/")
        .diagnostics(configured().clock(move || clock.load(Ordering::SeqCst)))
        .unwrap();
    let browser = client(service.clone());
    let issued = login(&browser, "/_Nancy", PASSWORD).await;
    issued.assert_status(StatusCode::SEE_OTHER);
    let original = auth_cookie(&issued);
    now.store(900, Ordering::SeqCst);
    browser
        .get("/_Nancy")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK);
    now.store(1100, Ordering::SeqCst);
    browser
        .get("/_Nancy")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK);
    now.store(2100, Ordering::SeqCst);
    browser
        .get("/_Nancy")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::SEE_OTHER);
    let issued = login(&browser, "/_Nancy", PASSWORD).await;
    let stolen = auth_cookie(&issued);
    let csrf = token(&browser, "/_Nancy").await;
    browser
        .request(Method::POST, "/_Nancy/logout")
        .header("x-csrf-token", &csrf)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::SEE_OTHER);
    Browser::new(service.clone())
        .get("/_Nancy/api/information")
        .header("cookie", &stolen)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    Browser::new(service.clone())
        .get("/_Nancy/api/information")
        .header("cookie", &original)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    Browser::new(service)
        .get("/_Nancy/api/information")
        .header("cookie", "__ncd=tampered")
        .extension(Principal::authenticated("application-user"))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
}
#[tokio::test]
async fn runtime_configuration_is_authorized_csrf_protected_and_reset_on_new_installation() {
    let tracing = RequestTracing::default();
    let app = Nancy::new("/")
        .tracing(tracing.clone())
        .get("/hello/{name}", || "hello");
    let browser = client(app.diagnostics(configured()).unwrap());
    login(&browser, "/_Nancy", PASSWORD).await;
    browser
        .request(Method::POST, "/_Nancy/configuration")
        .header("content-type", "application/json")
        .body(r#"{"tracing":true}"#)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    let csrf = token(&browser, "/_Nancy").await;
    browser
        .request(Method::POST, "/_Nancy/configuration")
        .header("x-csrf-token", &csrf)
        .header("content-type", "application/json")
        .body(r#"{"tracing":true,"password":"do-not-change"}"#)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    browser
        .request(Method::POST, "/_Nancy/configuration")
        .header("x-csrf-token", &csrf)
        .header("content-type", "application/json")
        .body(r#"{"tracing":true}"#)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::SEE_OTHER);
    browser
        .get("/hello/private")
        .send()
        .await
        .unwrap()
        .assert_body("hello");
    assert_eq!(tracing.records().len(), 1);
    let traces = browser.get("/_Nancy/api/traces").send().await.unwrap();
    assert!(traces.text().unwrap().contains("/hello/{name}"));
    assert!(!traces.text().unwrap().contains("private"));
    browser
        .request(Method::POST, "/_Nancy/traces/clear")
        .header("x-csrf-token", &csrf)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::SEE_OTHER);
    assert!(tracing.records().is_empty());
    let restarted_tracing = RequestTracing::default();
    let restarted = client(
        Nancy::new("/")
            .tracing(restarted_tracing.clone())
            .diagnostics(configured())
            .unwrap(),
    );
    assert!(!restarted_tracing.is_enabled());
    login(&restarted, "/_Nancy", PASSWORD).await;
    let response = restarted
        .get("/_Nancy/api/configuration")
        .send()
        .await
        .unwrap();
    let config: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(config["tracing"], false);
    assert_eq!(config["settings_persisted"], false);
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Count {
    count: u32,
}
#[tokio::test]
async fn commands_are_typed_registered_bounded_redacted_and_can_render_native_templates() {
    let calls = Arc::new(AtomicUsize::new(0));
    let invoked = calls.clone();
    let command=DiagnosticCommand::new("count","Count a bounded amount",move|args:Count,_ctx|{let invoked=invoked.clone();async move{
        invoked.fetch_add(1,Ordering::SeqCst);
        if args.count>10{return Err(DiagnosticError::InvalidArguments);}
        Ok(serde_json::json!({"count":args.count,"password":"secret-value","nested":{"access_token":"other-secret"}}))
    }}).unwrap().argument("count","Amount",DiagnosticArgumentKind::Number).unwrap();
    let custom = DiagnosticCommand::new(
        "render",
        "Render a native result",
        |args: Count, _ctx| async move { Ok(serde_json::json!({"count":args.count})) },
    )
    .unwrap()
    .view("Count.html")
    .unwrap();
    let failure = DiagnosticCommand::new(
        "fail",
        "A failing provider",
        |_: serde_json::Value, _ctx| async move { Err::<String, _>(DiagnosticError::Failed) },
    )
    .unwrap();
    let panic = DiagnosticCommand::new(
        "panic",
        "A panicking provider",
        |_: serde_json::Value, _ctx| async move {
            panic!("secret-provider-panic");
            #[allow(unreachable_code)]
            Ok::<_, DiagnosticError>("")
        },
    )
    .unwrap();
    let oversized = DiagnosticCommand::new(
        "large",
        "A bounded provider",
        |_: serde_json::Value, _ctx| async move { Ok("x".repeat(65537)) },
    )
    .unwrap();
    let config = configured()
        .command(command)
        .unwrap()
        .command(custom)
        .unwrap()
        .command(failure)
        .unwrap()
        .command(panic)
        .unwrap()
        .command(oversized)
        .unwrap()
        .template("Count.html", "<h2>Count {{ count }}</h2>")
        .unwrap();
    let browser = client(Nancy::new("/").diagnostics(config).unwrap());
    browser
        .request(Method::POST, "/_Nancy/commands/count")
        .body("{}")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    login(&browser, "/_Nancy", PASSWORD).await;
    let csrf = token(&browser, "/_Nancy").await;
    for (name, body, status) in [
        ("count", r#"{"count":3}"#, StatusCode::OK),
        ("count", r#"{"count":"bad"}"#, StatusCode::BAD_REQUEST),
        ("count", r#"{"count":11}"#, StatusCode::BAD_REQUEST),
        ("missing", "{}", StatusCode::NOT_FOUND),
        ("fail", "{}", StatusCode::INTERNAL_SERVER_ERROR),
        ("panic", "{}", StatusCode::INTERNAL_SERVER_ERROR),
        ("large", "{}", StatusCode::INTERNAL_SERVER_ERROR),
    ] {
        let result = browser
            .request(Method::POST, &format!("/_Nancy/commands/{name}"))
            .header("x-csrf-token", &csrf)
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        result.assert_status(status);
        for secret in ["secret-value", "other-secret", "secret-provider-panic"] {
            assert!(!result.text().unwrap().contains(secret));
        }
        if name == "count" && status == StatusCode::OK {
            assert!(result.text().unwrap().contains("[redacted]"));
        }
    }
    browser
        .request(Method::POST, "/_Nancy/commands/render")
        .header("x-csrf-token", &csrf)
        .header("content-type", "application/json")
        .body(r#"{"count":4}"#)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK)
        .assert_selector_text("h2", "Count 4");
    for (arguments, status) in [
        (r#"{"count":5}"#, StatusCode::OK),
        ("invalid-json", StatusCode::BAD_REQUEST),
    ] {
        let response = browser
            .request(Method::POST, "/_Nancy/commands/count")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!(
                "arguments={}&csrf_token={}",
                encode_component(arguments),
                encode_component(&csrf)
            ))
            .send()
            .await
            .unwrap();
        response.assert_status(status);
        assert!(!response.text().unwrap().contains("secret-value"));
        if status == StatusCode::OK {
            response.assert_selector("pre", 1);
        }
    }
    let requests = (1..=3).map(|count| {
        browser
            .request(Method::POST, "/_Nancy/commands/count")
            .header("x-csrf-token", &csrf)
            .header("content-type", "application/json")
            .body(serde_json::json!({"count":count}).to_string())
            .send()
    });
    for (index, response) in futures_util::future::join_all(requests)
        .await
        .into_iter()
        .enumerate()
    {
        let response = response.unwrap();
        response.assert_status(StatusCode::OK);
        let value: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(value["count"], index + 1);
        assert_eq!(value["password"], "[redacted]");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 6);
    let metadata = browser.get("/_Nancy/api/commands").send().await.unwrap();
    assert!(metadata.text().unwrap().contains("Amount"));
}
#[tokio::test]
async fn secure_defaults_verified_proxy_subpaths_and_prefix_conflicts_are_enforced() {
    let config = Diagnostics::new(crypto())
        .enabled(true)
        .password(PASSWORD)
        .unwrap();
    let service = Nancy::new("/")
        .routing_config(RouteConfiguration {
            application_base: "/app".into(),
            ..Default::default()
        })
        .trusted_proxies(TrustedProxies::new(["127.0.0.1"]).unwrap())
        .diagnostics(config)
        .unwrap();
    let browser = client(service.clone())
        .origin("https://public.test")
        .unwrap();
    browser
        .get("/app/_Nancy/login")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK);
    let info = ConnectionInfo {
        peer: "127.0.0.1:1234".parse().unwrap(),
        local: "127.0.0.1:3000".parse().unwrap(),
    };
    let proxy = client(service.clone())
        .fixture(
            &BrowserFixture::new()
                .extension(info)
                .header("forwarded", "for=198.51.100.1;proto=https;host=public.test")
                .unwrap(),
        )
        .origin("http://public.test")
        .unwrap();
    let result = proxy.get("/app/_Nancy/login").send().await.unwrap();
    result.assert_status(StatusCode::OK);
    let cookie = result.headers["set-cookie"].to_str().unwrap();
    assert!(
        cookie.contains("Secure")
            && cookie.contains("HttpOnly")
            && cookie.contains("SameSite=Strict")
            && cookie.contains("Path=/app/_Nancy")
    );
    Browser::new(service)
        .get("/app/_Nancy/login")
        .header("x-forwarded-proto", "https")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    assert!(
        Nancy::new("/")
            .get("/_Nancy/user", || "conflict")
            .diagnostics(configured())
            .is_err()
    );
    for path in [
        "/", "//evil", "/../ops", "/a//b", "/a%2fb", "/a b", "/{name}",
    ] {
        assert!(
            Diagnostics::new(crypto())
                .configuration(DiagnosticsConfiguration {
                    path: path.into(),
                    ..Default::default()
                })
                .is_err(),
            "{path}"
        );
    }
}
#[tokio::test]
async fn provider_deadlines_session_capacity_and_configuration_errors_are_bounded() {
    let pending = DiagnosticCommand::new(
        "wait",
        "A cancellable provider",
        |_: serde_json::Value, _ctx| async move {
            std::future::pending::<Result<String, DiagnosticError>>().await
        },
    )
    .unwrap();
    let service = Nancy::new("/")
        .diagnostics(
            configured()
                .timeout(Duration::from_secs(5))
                .unwrap()
                .session_limit(1)
                .unwrap()
                .command(pending)
                .unwrap(),
        )
        .unwrap();
    let first = client(service.clone());
    login(&first, "/_Nancy", PASSWORD)
        .await
        .assert_status(StatusCode::SEE_OTHER);
    let second = client(service);
    login(&second, "/_Nancy", PASSWORD)
        .await
        .assert_status(StatusCode::TOO_MANY_REQUESTS);
    let csrf = token(&first, "/_Nancy").await;
    first
        .request(Method::POST, "/_Nancy/commands/wait")
        .extension(
            RequestControl::default()
                .with_deadline(tokio::time::Instant::now() + Duration::from_millis(30)),
        )
        .header("x-csrf-token", &csrf)
        .header("content-type", "application/json")
        .body("{}")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::GATEWAY_TIMEOUT);
    assert!(Diagnostics::new(crypto()).password("short").is_err());
    assert!(Diagnostics::new(crypto()).session_limit(0).is_err());
    assert!(Diagnostics::new(crypto()).timeout(Duration::ZERO).is_err());
    let duplicate = DiagnosticCommand::new(
        "same",
        "A command",
        |_: serde_json::Value, _ctx| async move { Ok(1) },
    )
    .unwrap();
    assert!(
        configured()
            .command(duplicate.clone())
            .unwrap()
            .command(duplicate)
            .is_err()
    );
}
