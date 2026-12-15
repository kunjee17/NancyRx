use nancyrx::{Browser, Context, Nancy, StatusCode};

#[tokio::test]
async fn optional_provided_omitted_and_default_values_follow_golden_paths() {
    let app = Nancy::new("/api")
        .routing_config(nancyrx::RouteConfiguration::strict())
        .get("/users/{name?}", |ctx: &Context| {
            ctx.param("name").unwrap_or("absent").to_owned()
        })
        .get("/pages/{page?1}", |ctx: &Context| {
            ctx.params["page"].clone()
        });
    assert_eq!(app.routes().len(), 2);
    assert_eq!(app.routes()[0].pattern, "/api/pages/{page?1}");
    let browser = Browser::new(app);
    for (path, expected) in [
        ("/api/users", "absent"),
        ("/api/users/Nancy", "Nancy"),
        ("/api/pages", "1"),
        ("/api/pages/42", "42"),
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
    browser
        .get("/api/users/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    browser
        .get("/api/pages/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn optional_middle_segments_and_following_captures_are_independent() {
    let app = Nancy::new("/api")
        .routing_config(nancyrx::RouteConfiguration::strict())
        .get("/{lang?en}/users/{id}", |ctx: &Context| {
            format!("{}:{}", ctx.params["lang"], ctx.params["id"])
        });
    let browser = Browser::new(app);
    for (path, expected) in [
        ("/api/users/7", "en:7"),
        ("/api/fr/users/8", "fr:8"),
        ("/api/%E9%9B%AA/users/9", "雪:9"),
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
    browser
        .get("/api//users/7")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn root_omission_and_default_literals_do_not_double_decode() {
    let browser = Browser::new(
        Nancy::new("/").get("/{value?%20}", |ctx: &Context| ctx.params["value"].clone()),
    );
    for (path, expected) in [("/", "%20"), ("/%2520", "%20"), ("/%20", " ")] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
}

#[test]
fn malformed_and_ambiguous_optional_declarations_fail_at_startup() {
    for path in [
        "/{?default}",
        "/{x??default}",
        "/x?query",
        "/{x",
        "/x}",
        "/{{x}}",
        "/prefix{x?}",
        "/{x?}/{x}",
        "/{x?}/{y?}",
    ] {
        assert!(
            std::panic::catch_unwind(|| Nancy::new("/").get(path, || "bad")).is_err(),
            "accepted {path}"
        );
    }
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/")
            .get("/users/{name?}", || "optional")
            .get("/users", || "ambiguous"))
        .is_err()
    );
    let many = (0..9)
        .map(|i| format!("/{{x{i}?}}/literal{i}"))
        .collect::<String>();
    assert!(std::panic::catch_unwind(|| Nancy::new("/").get(&many, || "bad")).is_err());
}

#[tokio::test]
async fn defaults_stay_scoped_to_route_and_module_hooks() {
    let app = Nancy::new("/")
        .include(
            Nancy::new("/a")
                .get("/{id?one}", |ctx: &Context| ctx.params["id"].clone())
                .before(|ctx| {
                    assert_eq!(ctx.param("id"), Some("one"));
                    None::<StatusCode>
                }),
        )
        .include(Nancy::new("/b").get("/{id?two}", |ctx: &Context| ctx.params["id"].clone()));
    let browser = Browser::new(app);
    browser.get("/a").send().await.unwrap().assert_body("one");
    browser.get("/b").send().await.unwrap().assert_body("two");
}

#[cfg(feature = "macros")]
#[tokio::test]
async fn macro_uses_the_same_optional_grammar() {
    let browser = Browser::new(
        nancyrx::nancy! { "/" {get "/{name?Nancy}" => |ctx|ctx.params["name"].clone();} },
    );
    browser.get("/").send().await.unwrap().assert_body("Nancy");
    browser
        .get("/Rust")
        .send()
        .await
        .unwrap()
        .assert_body("Rust");
}
