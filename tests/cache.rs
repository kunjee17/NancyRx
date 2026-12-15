use nancyrx::{Browser, CachePolicy, Context, Json, Method, Nancy, StatusCode, response};
use serde_json::json;
use std::time::{Duration, UNIX_EPOCH};
#[tokio::test]
async fn conditional_cache_validators_precedence_methods_and_bodyless_responses() {
    let date = UNIX_EPOCH + Duration::from_secs(1_500_000_000);
    let policy = CachePolicy::new()
        .etag("\"v1\"")
        .unwrap()
        .last_modified(date)
        .unwrap()
        .cache_control("public, max-age=60")
        .unwrap();
    let browser = Browser::new(Nancy::new("/").get("/", move |ctx: &Context| {
        policy.apply(ctx, nancyrx::text("body"))
    }));
    for (etag, modified, status) in [
        (Some("\"v1\""), None, 304),
        (Some("W/\"v1\""), None, 304),
        (Some("\"other\", \"v1\""), None, 304),
        (Some("*"), None, 304),
        (Some("\"v2\""), Some("Fri, 14 Jul 2017 02:40:00 GMT"), 200),
        (None, Some("Fri, 14 Jul 2017 02:40:00 GMT"), 304),
        (None, Some("Thu, 13 Jul 2017 02:40:00 GMT"), 200),
        (None, Some("bad date"), 200),
    ] {
        let mut request = browser.get("/");
        if let Some(etag) = etag {
            request = request.header("if-none-match", etag);
        }
        if let Some(modified) = modified {
            request = request.header("if-modified-since", modified);
        }
        let r = request.send().await.unwrap();
        assert_eq!(r.status.as_u16(), status);
        r.assert_header("etag", "\"v1\"")
            .assert_header("cache-control", "public, max-age=60");
        if status == 304 {
            r.assert_body("");
        }
    }
    assert!(CachePolicy::new().etag("unquoted").is_err());
    assert!(CachePolicy::new().etag("\"bad\r\n\"").is_err());
    assert!(
        CachePolicy::new()
            .last_modified(UNIX_EPOCH - Duration::from_secs(1))
            .is_err()
    );
    assert!(CachePolicy::new().cache_control("a\r\nb").is_err());
    let policy = CachePolicy::new().etag("\"v1\"").unwrap();
    Browser::new(Nancy::new("/").post("/", move |ctx: &Context| {
        policy.apply(ctx, nancyrx::text("post"))
    }))
    .request(Method::POST, "/")
    .header("if-none-match", "*")
    .send()
    .await
    .unwrap()
    .assert_body("post");
}
#[tokio::test]
async fn jsonp_is_opt_in_validated_and_only_wraps_eligible_json() {
    let app = Nancy::new("/")
        .get("/", || Json(json!({"a":1})))
        .get("/explicit", || {
            response("explicit")
                .content_type("application/json")
                .header("etag", "\"explicit\"")
                .build()
        })
        .post("/", || Json(json!({"a":1})));
    Browser::new(app.clone())
        .get("/?callback=receive")
        .send()
        .await
        .unwrap()
        .assert_body(r#"{"a":1}"#);
    let browser = Browser::new(app.jsonp(true));
    browser
        .get("/?callback=app.receive")
        .send()
        .await
        .unwrap()
        .assert_body("app.receive({\"a\":1});")
        .assert_header("content-type", "application/javascript; charset=utf-8")
        .assert_header("cache-control", "no-store")
        .assert_header("x-content-type-options", "nosniff");
    for callback in [
        "alert(1)",
        "x;y",
        "a[0]",
        ".a",
        "a.",
        "a..b",
        "1name",
        "constructor.x",
        "a.__proto__",
        "a.prototype",
        "é",
        "x\n",
    ] {
        browser
            .get("/")
            .query("callback", callback)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::BAD_REQUEST);
    }
    browser
        .get("/")
        .query("callback", "a")
        .query("callback", "b")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    browser
        .get("/explicit?callback=a")
        .send()
        .await
        .unwrap()
        .assert_body("explicit")
        .assert_header("etag", "\"explicit\"");
    browser
        .request(Method::POST, "/?callback=a")
        .send()
        .await
        .unwrap()
        .assert_body(r#"{"a":1}"#);
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body(r#"{"a":1}"#);
}
