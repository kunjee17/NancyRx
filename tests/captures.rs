use nancyrx::{Browser, Context, Nancy, StatusCode, Url, encode_component};

#[tokio::test]
async fn capture_extraction_round_trips_generated_unicode_and_reserved_values() {
    let app = Nancy::new("/api").get("/{left}/{right}", |ctx: &Context| {
        let left = ctx.params.get("left").unwrap();
        let right = ctx.params.get("right").unwrap();
        assert_eq!(ctx.route.pattern, "/api/{left}/{right}");
        assert!(ctx.path().starts_with("/api/"));
        format!("{left}\n{right}")
    });
    let browser = Browser::new(app);
    let url = Url::new("").unwrap();
    let alphabet = [
        'a', 'Z', '0', ' ', '/', '%', '+', '?', '#', '雪', 'é', '😀', '\0',
    ];
    for (index, a) in alphabet.iter().enumerate() {
        for b in alphabet {
            let left = format!("{a}{b}{index}");
            let right = format!("%20{b}{a}");
            let path = url
                .route("/api/{left}/{right}", &[("left", &left), ("right", &right)])
                .unwrap();
            browser
                .get(&path)
                .send()
                .await
                .unwrap()
                .assert_status(StatusCode::OK)
                .assert_body(format!("{left}\n{right}"));
        }
    }
}

#[tokio::test]
async fn encoded_separator_stays_data_and_percent_decoding_occurs_once() {
    let app = Nancy::new("/")
        .get("/files/{name}", |ctx: &Context| {
            format!("{}|{}", ctx.path(), ctx.params["name"])
        })
        .get("/files/a/b", || "literal");
    let browser = Browser::new(app);
    for (path, expected) in [
        ("/files/a%2Fb", "/files/a%2Fb|a/b"),
        ("/files/%252F", "/files/%252F|%2F"),
        ("/files/a+b", "/files/a+b|a+b"),
        ("/files/%E9%9B%AA", "/files/%E9%9B%AA|雪"),
        ("/files/a/b", "literal"),
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
    assert_eq!(encode_component("a/b"), "a%2Fb");
}

#[tokio::test]
async fn empty_segments_do_not_satisfy_required_captures() {
    let browser = Browser::new(Nancy::new("/").get("/a/{one}/{two}", || "matched"));
    for path in ["/a/", "/a//two", "/a/one/", "/a/one//", "/a/one/two/extra"] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::NOT_FOUND);
    }
    browser
        .get("/a/one/two?query=/more")
        .send()
        .await
        .unwrap()
        .assert_body("matched");
}

#[tokio::test]
async fn malformed_escape_or_utf8_never_reaches_before_hooks_or_handler() {
    let browser = Browser::new(
        Nancy::new("/")
            .get("/{one}/{two}", || -> &'static str {
                panic!("invalid capture reached handler")
            })
            .before(|_| -> Option<StatusCode> { panic!("invalid capture reached hook") }),
    );
    for invalid in [
        "%",
        "%0",
        "%GG",
        "%FF",
        "%C0%AF",
        "%ED%A0%80",
        "%F4%90%80%80",
    ] {
        for path in [format!("/{invalid}/good"), format!("/good/{invalid}")] {
            browser
                .get(&path)
                .send()
                .await
                .unwrap()
                .assert_status(StatusCode::BAD_REQUEST);
        }
    }
}
