pub mod example {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/support/hosted_app.rs"
    ));
}
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use nancyrx::{Browser, ConnectionInfo, Method, StatusCode};
use std::collections::HashMap;
fn values() -> HashMap<String, String> {
    HashMap::from([
        (
            "NANCY_SECURITY_KEY".into(),
            URL_SAFE_NO_PAD.encode([42; 64]),
        ),
        ("NANCY_BEARER_TOKEN".into(), "x".repeat(32)),
        ("NANCY_BIND".into(), "127.0.0.1:0".into()),
        ("NANCY_BASE".into(), "/app".into()),
        ("NANCY_ALLOW_HTTP".into(), "1".into()),
    ])
}
#[test]
fn deployment_configuration_rejects_missing_or_invalid_values() {
    assert!(example::Deployment::from_values(|_| None).is_err());
    for (key, value) in [
        ("NANCY_BIND", "invalid"),
        ("NANCY_BASE", "//other"),
        ("NANCY_ALLOW_HTTP", "yes"),
        ("NANCY_CONNECTION_LIMIT", "0"),
        ("NANCY_DRAIN_SECONDS", "bad"),
        ("NANCY_TRUSTED_PROXIES", "anyone"),
        ("NANCY_BEARER_TOKEN", "short"),
    ] {
        let mut values = values();
        values.insert(key.into(), value.into());
        assert!(
            example::Deployment::from_values(|key| values.get(key).cloned()).is_err(),
            "{key}"
        );
    }
    let mut values = values();
    values.insert("NANCY_SECURITY_KEY".into(), "bad key".into());
    let config = example::Deployment::from_values(|key| values.get(key).cloned()).unwrap();
    assert!(config.application().is_err());
}
#[tokio::test]
async fn deployed_application_has_embedded_views_assets_authenticated_csrf_and_sessions() {
    let values = values();
    let config = example::Deployment::from_values(|key| values.get(key).cloned()).unwrap();
    let browser = Browser::new(config.application().unwrap());
    let home = browser.get("/app/").send().await.unwrap();
    home.assert_status(StatusCode::OK);
    assert!(
        home.text()
            .unwrap()
            .replace("&#x2f;", "/")
            .contains("/app/assets/app.css"),
        "{}",
        home.text().unwrap()
    );
    browser
        .get("/app/assets/app.css")
        .send()
        .await
        .unwrap()
        .assert_body("body { font-family: sans-serif; }");
    browser
        .get("/app/health")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
    browser
        .get("/app/api")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    let token = format!("Bearer {}", "x".repeat(32));
    let form = browser
        .get("/app/api/form")
        .header("authorization", &token)
        .send()
        .await
        .unwrap();
    form.assert_status(StatusCode::OK);
    let client = form.headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let csrf = form
        .text()
        .unwrap()
        .split("value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let saved = browser
        .request(Method::POST, "/app/api/preferences")
        .header("authorization", &token)
        .header("cookie", client)
        .header("x-csrf-token", csrf)
        .send()
        .await
        .unwrap();
    saved.assert_status(StatusCode::OK);
    let session = saved.headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    browser
        .get("/app/api/preferences")
        .header("authorization", &token)
        .header("cookie", session)
        .send()
        .await
        .unwrap()
        .assert_body("dark");
    browser
        .get("/app/api/preferences")
        .header("authorization", &token)
        .send()
        .await
        .unwrap()
        .assert_body("default");
}
#[tokio::test]
async fn deployed_production_settings_accept_only_verified_proxy_https() {
    let mut values = values();
    values.remove("NANCY_ALLOW_HTTP");
    values.insert("NANCY_TRUSTED_PROXIES".into(), "127.0.0.1/32".into());
    let config = example::Deployment::from_values(|key| values.get(key).cloned()).unwrap();
    let browser = Browser::new(config.application().unwrap());
    let token = format!("Bearer {}", "x".repeat(32));
    browser
        .get("/app/api")
        .header("authorization", &token)
        .header("x-forwarded-proto", "https")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    let response = browser
        .get("/app/api")
        .header("authorization", &token)
        .extension(ConnectionInfo {
            peer: "127.0.0.1:1234".parse().unwrap(),
            local: "127.0.0.1:3000".parse().unwrap(),
        })
        .header("x-forwarded-for", "198.51.100.1")
        .header("x-forwarded-proto", "https")
        .header("x-forwarded-host", "public.test:8443")
        .send()
        .await
        .unwrap();
    response.assert_status(StatusCode::OK);
    assert!(
        response
            .text()
            .unwrap()
            .contains("https://public.test:8443/app/api")
    );
}

#[cfg(feature = "websockets")]
#[tokio::test]
async fn deployed_websocket_echo_uses_host_shutdown() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let values = values();
    let config = example::Deployment::from_values(|key| values.get(key).cloned()).unwrap();
    let host = nancyrx::Host::new()
        .start("127.0.0.1:0", config.application().unwrap())
        .await
        .unwrap();
    let mut request = format!("ws://{}/app/api/ws", host.address())
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        "authorization",
        format!("Bearer {}", "x".repeat(32)).parse().unwrap(),
    );
    let stream = tokio::net::TcpStream::connect(host.address())
        .await
        .unwrap();
    let (mut socket, _) = tokio_tungstenite::client_async(request, stream)
        .await
        .unwrap();
    for message in [
        nancyrx::WebSocketMessage::Text("hello".into()),
        nancyrx::WebSocketMessage::Binary(vec![1, 2].into()),
    ] {
        socket.send(message.clone()).await.unwrap();
        assert_eq!(socket.next().await.unwrap().unwrap(), message);
    }
    assert_eq!(host.shutdown().await.unwrap().aborted, 0);
    assert!(socket.next().await.unwrap().unwrap().is_close());
}
