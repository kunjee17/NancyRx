pub mod guide {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/support/nancyfx_guide.rs"
    ));
}
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use nancyrx::{Browser, Method, StatusCode};
use std::collections::BTreeMap;
fn values() -> BTreeMap<&'static str, String> {
    BTreeMap::from([
        ("NANCY_SECURITY_KEY", URL_SAFE_NO_PAD.encode([42; 64])),
        ("NANCY_EXAMPLE_PASSWORD", "a-long-example-password".into()),
        (
            "NANCY_BEARER_TOKEN",
            "an-example-bearer-token-of-32-bytes".into(),
        ),
    ])
}
#[tokio::test]
async fn guide_requires_valid_secrets_and_https_unless_explicitly_overridden() {
    for missing in [
        "NANCY_SECURITY_KEY",
        "NANCY_EXAMPLE_PASSWORD",
        "NANCY_BEARER_TOKEN",
    ] {
        let mut input = values();
        input.remove(missing);
        assert!(guide::from_values(|name| input.get(name).cloned()).is_err());
    }
    for (name, bad) in [
        ("NANCY_SECURITY_KEY", "!"),
        ("NANCY_SECURITY_KEY", "YQ"),
        ("NANCY_EXAMPLE_PASSWORD", "short"),
        ("NANCY_BEARER_TOKEN", "short"),
        ("NANCY_ALLOW_HTTP", "true"),
    ] {
        let mut input = values();
        input.insert(name, bad.into());
        assert!(
            guide::from_values(|name| input.get(name).cloned()).is_err(),
            "{name}"
        );
    }
    for flag in [None, Some("0")] {
        let mut input = values();
        if let Some(flag) = flag {
            input.insert("NANCY_ALLOW_HTTP", flag.into());
        }
        let app = guide::from_values(|name| input.get(name).cloned()).unwrap();
        Browser::new(app)
            .get("/")
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::FORBIDDEN);
    }
    let mut input = values();
    input.insert("NANCY_ALLOW_HTTP", "1".into());
    let browser = Browser::new(guide::from_values(|name| input.get(name).cloned()).unwrap());
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("Hello, NancyRx!");
    browser
        .get("/ui/login")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK);
    browser
        .request(Method::POST, "/ui/login")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("user=alice&password=wrong")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    browser
        .get("/api/greet/Nancy")
        .header("authorization", "Bearer wrong")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    browser
        .get("/api/greet/Nancy")
        .header(
            "authorization",
            &format!("Bearer {}", input["NANCY_BEARER_TOKEN"]),
        )
        .header("accept", "application/json")
        .send()
        .await
        .unwrap()
        .assert_body(r#"{"hello":"Nancy"}"#);
}

fn cookie(response: &nancyrx::BrowserResponse, name: &str) -> String {
    response
        .headers
        .get_all("set-cookie")
        .iter()
        .find_map(|header| {
            let value = header.to_str().unwrap();
            value
                .starts_with(&format!("{name}="))
                .then(|| value.split(';').next().unwrap().to_owned())
        })
        .expect("expected cookie")
}
#[tokio::test]
async fn guide_forms_login_session_logout_and_typed_api_validation_are_composable() {
    let mut input = values();
    input.insert("NANCY_ALLOW_HTTP", "1".into());
    let browser = Browser::new(guide::from_values(|name| input.get(name).cloned()).unwrap());
    let response = browser.get("/ui/token").send().await.unwrap();
    let csrf = cookie(&response, "_nrx_csrf");
    let token = response.text().unwrap();
    let login = browser
        .request(Method::POST, "/ui/login")
        .header("cookie", &csrf)
        .header("x-csrf-token", token)
        .header("content-type", "application/x-www-form-urlencoded")
        .body("user=alice&password=a-long-example-password")
        .send()
        .await
        .unwrap();
    login.assert_status(StatusCode::FOUND);
    let auth = cookie(&login, "_nrx_auth");
    let cookies = format!("{csrf}; {auth}");
    let home = browser
        .get("/ui")
        .header("cookie", &cookies)
        .send()
        .await
        .unwrap();
    home.assert_status(StatusCode::OK);
    assert!(home.text().unwrap().contains("Hello, alice!"));
    browser
        .get("/ui/preferences")
        .header("cookie", &cookies)
        .send()
        .await
        .unwrap()
        .assert_body("default");
    let authenticated_token = browser
        .get("/ui/token")
        .header("cookie", &cookies)
        .send()
        .await
        .unwrap();
    let token = authenticated_token.text().unwrap();
    let saved = browser
        .request(Method::POST, "/ui/preferences")
        .header("cookie", &cookies)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap();
    let session = cookie(&saved, "_nrx_session");
    browser
        .get("/ui/preferences")
        .header("cookie", &format!("{cookies}; {session}"))
        .send()
        .await
        .unwrap()
        .assert_body("dark");
    browser
        .get("/api/greet/Nancy")
        .header("cookie", &cookies)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    browser
        .request(Method::POST, "/ui/logout")
        .header("cookie", &cookies)
        .header("x-csrf-token", token)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FOUND);
    for (title, status) in [
        ("ready", StatusCode::OK),
        ("", StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        browser
            .request(Method::POST, "/api/messages")
            .header(
                "authorization",
                &format!("Bearer {}", input["NANCY_BEARER_TOKEN"]),
            )
            .header("content-type", "application/json")
            .body(serde_json::json!({"title":title}).to_string())
            .send()
            .await
            .unwrap()
            .assert_status(status);
    }
}
