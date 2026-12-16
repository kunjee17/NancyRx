use nancyrx::*;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
fn crypto(byte: u8) -> Cryptography {
    Cryptography::new(
        KeyRing::new(
            "key",
            [KeyMaterial::new("key", KeyBytes::from_slice(&[byte; 64]).unwrap()).unwrap()],
        )
        .unwrap(),
    )
    .unwrap()
}
fn cookie(response: &BrowserResponse) -> String {
    response
        .headers
        .get_all("set-cookie")
        .iter()
        .find(|value| value.to_str().unwrap().starts_with("_nrx_session="))
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .into()
}
fn app(byte: u8) -> Nancy {
    Nancy::new("/")
        .sessions(Sessions::cookie(crypto(byte)))
        .unwrap()
        .get("/", |ctx: &Context| {
            ctx.session()
                .get::<String>("name")
                .map(|v| v.unwrap_or_default())
        })
        .post("/set", |ctx: &Context| {
            ctx.session()
                .insert("name", ctx.query.get("value").unwrap_or("one"))
        })
        .post("/remove", |ctx: &Context| ctx.session().remove("name"))
        .post("/clear", |ctx: &Context| ctx.session().clear())
        .get("/untouched", || "public")
}
#[tokio::test]
async fn sessions_persist_across_instances_update_delete_and_remain_client_local() {
    let first = Browser::new(app(42));
    let untouched = first.get("/untouched").send().await.unwrap();
    assert!(!untouched.headers.contains_key("set-cookie"));
    let created = first
        .request(Method::POST, "/set")
        .query("value", "alice")
        .send()
        .await
        .unwrap();
    created.assert_status(StatusCode::OK);
    let alice = cookie(&created);
    assert!(!alice.contains("alice"));
    let restarted = Browser::new(app(42));
    restarted
        .get("/")
        .header("cookie", &alice)
        .send()
        .await
        .unwrap()
        .assert_body("alice")
        .assert_header("cache-control", "no-store");
    restarted.get("/").send().await.unwrap().assert_body("");
    let updated = restarted
        .request(Method::POST, "/set")
        .header("cookie", &alice)
        .query("value", "bob")
        .send()
        .await
        .unwrap();
    let bob = cookie(&updated);
    restarted
        .get("/")
        .header("cookie", &bob)
        .send()
        .await
        .unwrap()
        .assert_body("bob");
    restarted
        .get("/")
        .header("cookie", &alice)
        .send()
        .await
        .unwrap()
        .assert_body("alice");
    for path in ["/remove", "/clear"] {
        let response = restarted
            .request(Method::POST, path)
            .header("cookie", &bob)
            .send()
            .await
            .unwrap();
        assert!(
            response.headers["set-cookie"]
                .to_str()
                .unwrap()
                .contains("Max-Age=0")
        );
    }
}
#[tokio::test]
async fn invalid_expired_and_wrong_key_sessions_recover_with_deletion() {
    let clock = Arc::new(AtomicU64::new(100));
    let copy = clock.clone();
    let browser = Browser::new(app(42).security_clock(move || copy.load(Ordering::SeqCst)));
    let response = browser.request(Method::POST, "/set").send().await.unwrap();
    let saved = cookie(&response);
    clock.store(4000, Ordering::SeqCst);
    let expired = browser
        .get("/")
        .header("cookie", &saved)
        .send()
        .await
        .unwrap();
    expired.assert_body("");
    assert!(expired.headers.contains_key("set-cookie"));
    let wrong = Browser::new(app(43))
        .get("/")
        .header("cookie", &saved)
        .send()
        .await
        .unwrap();
    wrong.assert_body("");
    assert!(wrong.headers.contains_key("set-cookie"));
    for value in ["%%%".to_owned(), "x".repeat(4000)] {
        let response = browser
            .get("/")
            .header("cookie", &format!("_nrx_session={value}"))
            .send()
            .await
            .unwrap();
        response.assert_body("");
        assert!(
            response.headers["set-cookie"]
                .to_str()
                .unwrap()
                .contains("Max-Age=0")
        );
    }
}
#[tokio::test]
async fn session_limits_disabled_behavior_and_failed_requests_do_not_commit() {
    let browser = Browser::new(Nancy::new("/").get("/", |ctx: &Context| {
        let session = ctx.session();
        assert!(!session.has_changed());
        assert!(session.is_empty().is_err());
        session.insert("x", 1)
    }));
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR);
    let browser = Browser::new(
        app(42)
            .get("/limit", |ctx: &Context| {
                let session = ctx.session();
                assert!(session.insert("huge", "x".repeat(2000)).is_err());
                assert!(session.is_empty().unwrap());
                assert!(!session.has_changed());
                "ok"
            })
            .get("/fail", |ctx: &Context| {
                ctx.session().insert("x", 1).unwrap();
                StatusCode::INTERNAL_SERVER_ERROR
            }),
    );
    browser
        .get("/limit")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
    let response = browser.get("/fail").send().await.unwrap();
    assert!(!response.headers.contains_key("set-cookie"));
}
struct Failing;
impl SessionSerializer for Failing {
    fn serialize(
        &self,
        _: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Vec<u8>, SecurityError> {
        Err(SecurityError("private serializer error"))
    }
    fn deserialize(
        &self,
        _: &[u8],
    ) -> Result<serde_json::Map<String, serde_json::Value>, SecurityError> {
        Err(SecurityError("private deserialize error"))
    }
}
#[tokio::test]
async fn serializer_failures_and_parallel_clients_have_no_shared_mutations() {
    let browser = Browser::new(
        Nancy::new("/")
            .sessions(Sessions::cookie(crypto(42)).serializer(Failing))
            .unwrap()
            .post("/", |ctx: &Context| ctx.session().insert("x", 1)),
    );
    let response = browser.request(Method::POST, "/").send().await.unwrap();
    response
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
    assert!(!response.headers.contains_key("set-cookie"));
    let browser = Browser::new(app(42));
    let a = browser.request(Method::POST, "/set").query("value", "A");
    let b = browser.request(Method::POST, "/set").query("value", "B");
    let (a, b) = tokio::join!(a.send(), b.send());
    let a = cookie(&a.unwrap());
    let b = cookie(&b.unwrap());
    browser
        .get("/")
        .header("cookie", &a)
        .send()
        .await
        .unwrap()
        .assert_body("A");
    browser
        .get("/")
        .header("cookie", &b)
        .send()
        .await
        .unwrap()
        .assert_body("B");
}
