use nancyrx::{Browser, Context, Nancy, StatusCode};

#[tokio::test]
async fn nancy_two_named_regex_fixture_matches_complete_segments() {
    let browser = Browser::new(
        Nancy::new("/").get(r"/regex/(?<foo>\d{2,4})/{bar}", |ctx: &Context| {
            format!("RegEx {} {}", ctx.params["foo"], ctx.params["bar"])
        }),
    );
    browser
        .get("/regex/1234/test")
        .send()
        .await
        .unwrap()
        .assert_body("RegEx 1234 test");
    for path in ["/regex/1/test", "/regex/12345/test", "/regex/x123x/test"] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn composite_segments_preserve_multiple_values_and_empty_parts() {
    let browser = Browser::new(
        Nancy::new("/files").get("/{file}.{extension}", |ctx: &Context| {
            format!("{}:{}", ctx.params["file"], ctx.params["extension"])
        }),
    );
    for (path, expected) in [
        ("/files/readme.txt", "readme:txt"),
        ("/files/archive.tar.gz", "archive.tar:gz"),
        ("/files/.txt", ":txt"),
        ("/files/readme.", "readme:"),
        ("/files/a%2Fb.txt", "a/b:txt"),
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
}

#[tokio::test]
async fn noncapturing_expressions_and_unicode_preserve_segment_boundaries() {
    let browser = Browser::new(
        Nancy::new("/").get(r"/(?:cat|dog)/(?<name>\p{L}+)", |ctx: &Context| {
            ctx.params["name"].clone()
        }),
    );
    browser
        .get("/cat/%E9%9B%AA")
        .send()
        .await
        .unwrap()
        .assert_body("雪");
    browser
        .get("/dog/caf%C3%A9")
        .send()
        .await
        .unwrap()
        .assert_body("café");
    browser
        .get("/cat/a%2Fb")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    let browser = Browser::new(Nancy::new("/").get(r"/(?<name>.+)/end", |ctx: &Context| {
        ctx.params["name"].clone()
    }));
    browser
        .get("/a%2Fb/end")
        .send()
        .await
        .unwrap()
        .assert_body("a/b");
    browser
        .get("/a/b/end")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn whole_path_regex_and_optional_segments_compose_under_module_prefixes() {
    let browser = Browser::new(
        Nancy::new("/api")
            .get(
                r"/^(?:(?<name>[a-z]{3,10})/(?<action>[a-z]{5,10}))$",
                |ctx: &Context| format!("{}:{}", ctx.params["name"], ctx.params["action"]),
            )
            .get(r"/users/{lang?en}/(?<id>\d{2})", |ctx: &Context| {
                format!("{}:{}", ctx.params["lang"], ctx.params["id"])
            }),
    );
    browser
        .get("/api/alice/delete")
        .send()
        .await
        .unwrap()
        .assert_body("alice:delete");
    browser
        .get("/api/alice/delete/extra")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    browser
        .get("/api/users/42")
        .send()
        .await
        .unwrap()
        .assert_body("en:42");
    browser
        .get("/api/users/fr/42")
        .send()
        .await
        .unwrap()
        .assert_body("fr:42");
}

#[test]
fn unsupported_dotnet_constructs_and_invalid_patterns_fail_at_startup() {
    for path in [
        r"/(?<x>a)\k<x>",
        r"/(?=x)x",
        r"/(?<=x)y",
        r"/(unclosed",
        r"/(?<x>[)",
        r"/(?<x>a{100000000})",
        r"/(?<x>a)/(?<x>b)",
        r"/^(?<x>.+)",
        r"/^(?<x>.+)$/suffix",
    ] {
        assert!(
            std::panic::catch_unwind(|| Nancy::new("/").get(path, || "bad")).is_err(),
            "accepted {path}"
        );
    }
}

#[tokio::test]
async fn adversarial_nested_repetition_has_bounded_input_and_no_backtracking() {
    let browser = Browser::new(Nancy::new("/").get(r"/(?<x>(a+)+)", || "matched"));
    browser
        .get(&format!("/{}!", "a".repeat(10000)))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    browser
        .get(&format!("/{}", "a".repeat(16384)))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::URI_TOO_LONG);
}
