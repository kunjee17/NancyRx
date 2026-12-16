mod example {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/support/security.rs"
    ));
}
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use nancyrx::*;

#[test]
fn example_key_configuration_rejects_bad_input_and_reuses_persisted_keys() {
    for encoded in [
        "not a key!".into(),
        String::new(),
        URL_SAFE_NO_PAD.encode([42; 63]),
        URL_SAFE_NO_PAD.encode([42; 65]),
    ] {
        assert!(example::configured_application(&encoded).is_err());
    }
    let encoded = URL_SAFE_NO_PAD.encode([42; 64]);
    let first = example::configured_application(&encoded).unwrap();
    let restarted = example::configured_application(&encoded).unwrap();
    let token = first
        .configuration::<Cryptography>()
        .unwrap()
        .protect("restart", b"value")
        .unwrap();
    assert_eq!(
        restarted
            .configuration::<Cryptography>()
            .unwrap()
            .unprotect("restart", &token)
            .unwrap(),
        b"value"
    );
    let different = example::configured_application(&URL_SAFE_NO_PAD.encode([43; 64])).unwrap();
    assert!(
        different
            .configuration::<Cryptography>()
            .unwrap()
            .unprotect("restart", &token)
            .is_err()
    );
}
#[tokio::test]
async fn example_composes_bearer_auth_csrf_views_and_cookie_session_persistence() {
    let crypto = Cryptography::new(
        KeyRing::new(
            "key",
            [KeyMaterial::new("key", KeyBytes::from_slice(&[42; 64]).unwrap()).unwrap()],
        )
        .unwrap(),
    )
    .unwrap();
    let browser = Browser::new(example::application(crypto).unwrap());
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("Hello, NancyRx!\n");
    browser
        .get("/api")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    browser
        .get("/api")
        .header("authorization", "Bearer example")
        .send()
        .await
        .unwrap()
        .assert_body("Hello, alice!");
    let form = browser
        .get("/api/form")
        .header("authorization", "Bearer example")
        .send()
        .await
        .unwrap();
    form.assert_status(StatusCode::OK);
    assert!(form.text().unwrap().contains("name=\"csrf_token\""));
    let token = browser
        .get("/api/token")
        .header("authorization", "Bearer example")
        .send()
        .await
        .unwrap();
    let client = token.headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let saved = browser
        .request(Method::POST, "/api/preferences")
        .header("authorization", "Bearer example")
        .header("cookie", client)
        .header("x-csrf-token", token.text().unwrap())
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
        .get("/api/preferences")
        .header("authorization", "Bearer example")
        .header("cookie", session)
        .send()
        .await
        .unwrap()
        .assert_body("dark");
    browser
        .get("/api/preferences")
        .header("authorization", "Bearer example")
        .send()
        .await
        .unwrap()
        .assert_body("default");
}
