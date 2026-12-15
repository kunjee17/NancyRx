use nancyrx::{Browser, Context, Nancy, StatusCode};

#[tokio::test]
async fn greedy_capture_requires_one_or_more_nonempty_segments() {
    let browser = Browser::new(
        Nancy::new("/files")
            .routing_config(nancyrx::RouteConfiguration::strict())
            .get("/{path*}", |ctx: &Context| ctx.params["path"].clone()),
    );
    for (path, expected) in [
        ("/files/a", "a"),
        ("/files/a/b/c", "a/b/c"),
        ("/files/a%2Fb/%E9%9B%AA", "a/b/雪"),
        ("/files/%252F", "%2F"),
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
    for path in ["/files", "/files/", "/files//", "/files/a/", "/files/a//b"] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn middle_greedy_capture_stops_at_a_matching_literal_suffix() {
    let browser = Browser::new(
        Nancy::new("/api").get("/files/{path*}/download", |ctx: &Context| {
            ctx.params["path"].clone()
        }),
    );
    for (path, expected) in [
        ("/api/files/a/download", "a"),
        ("/api/files/a/b/download", "a/b"),
        ("/api/files/a/download/b/download", "a/download/b"),
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
    for path in [
        "/api/files/download",
        "/api/files/a/download/extra",
        "/api/files/a/other",
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn literal_and_ordinary_capture_alternatives_win_over_greedy_routes() {
    for reverse in [false, true] {
        let mut app = Nancy::new("/");
        if reverse {
            app = app.get("/files/{path*}", || "greedy");
        }
        app = app
            .get("/files/fixed", || "literal")
            .get("/files/{name}", || "capture");
        if !reverse {
            app = app.get("/files/{path*}", || "greedy");
        }
        let browser = Browser::new(app);
        for (path, expected) in [
            ("/files/fixed", "literal"),
            ("/files/other", "capture"),
            ("/files/a/b", "greedy"),
        ] {
            browser
                .get(path)
                .send()
                .await
                .unwrap()
                .assert_body(expected);
        }
    }
}

#[tokio::test]
async fn greedy_preserves_method_and_before_hook_contracts() {
    let browser = Browser::new(
        Nancy::new("/")
            .post("/files/{path*}", |ctx: &Context| ctx.params["path"].clone())
            .before(|ctx| {
                assert_eq!(ctx.param("path"), Some("a/b"));
                None::<StatusCode>
            }),
    );
    browser
        .get("/files/a/b")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::METHOD_NOT_ALLOWED)
        .assert_header("allow", "POST");
    browser
        .request(hyper::Method::POST, "/files/a/b")
        .send()
        .await
        .unwrap()
        .assert_body("a/b");
    browser
        .request(hyper::Method::POST, "/files/%FF")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
}

#[test]
fn malformed_and_ambiguous_greedy_declarations_fail_at_startup() {
    for path in [
        "/{*path}",
        "/{path**}",
        "/prefix{path*}",
        "/{path*}suffix",
        "/{a*}/{b*}",
        "/{x*}/{x}",
    ] {
        assert!(
            std::panic::catch_unwind(|| Nancy::new("/").get(path, || "bad")).is_err(),
            "accepted {path}"
        );
    }
}

#[tokio::test]
async fn matcher_work_is_bounded_by_startup_and_request_limits() {
    let template = format!("/{}", "a".repeat(8192));
    assert!(std::panic::catch_unwind(|| Nancy::new("/").get(&template, || "bad")).is_err());
    Browser::new(Nancy::new("/").get("/{path*}", || "matched"))
        .get(&format!("/{}", "a".repeat(16384)))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::URI_TOO_LONG);
}

#[cfg(feature = "macros")]
#[tokio::test]
async fn macro_supports_middle_greedy_captures() {
    let browser = Browser::new(
        nancyrx::nancy! { "/" { get "/{path*}/end" => |ctx|ctx.params["path"].clone(); } },
    );
    browser
        .get("/a/b/end")
        .send()
        .await
        .unwrap()
        .assert_body("a/b");
}
