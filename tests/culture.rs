use nancyrx::{
    Browser, Context, CultureFormatting, CultureSource, Cultures, Method, Nancy,
    RouteConfiguration, SessionCulture, StatusCode, negotiate,
};
fn cultures() -> Cultures {
    Cultures::new(["en", "fr", "fr-CA", "de"], "en").unwrap()
}
#[tokio::test]
async fn form_header_session_cookie_and_default_keep_nancy_precedence() {
    let browser = Browser::new(
        Nancy::new("/")
            .cultures(cultures())
            .get("/", |ctx: &Context| ctx.culture().name)
            .post("/", |ctx: &Context| ctx.culture().name),
    );
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("CurrentCulture=fr")
        .header("accept-language", "de")
        .extension(SessionCulture("fr-CA".into()))
        .cookie("CurrentCulture", "en")
        .send()
        .await
        .unwrap()
        .assert_body("fr");
    browser
        .get("/")
        .header("accept-language", "de")
        .extension(SessionCulture("fr-CA".into()))
        .cookie("CurrentCulture", "fr")
        .send()
        .await
        .unwrap()
        .assert_body("de");
    browser
        .get("/")
        .extension(SessionCulture("fr-CA".into()))
        .cookie("CurrentCulture", "fr")
        .send()
        .await
        .unwrap()
        .assert_body("fr-CA");
    browser
        .get("/")
        .cookie("CurrentCulture", "fr%2DCA")
        .send()
        .await
        .unwrap()
        .assert_body("fr-CA");
    browser.get("/").send().await.unwrap().assert_body("en");
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("CurrentCulture=unsupported")
        .header("accept-language", "de")
        .send()
        .await
        .unwrap()
        .assert_body("de");
}
#[tokio::test]
async fn language_weights_malformed_values_and_unsupported_highest_choice_are_defined() {
    let browser = Browser::new(
        Nancy::new("/")
            .cultures(cultures())
            .get("/", |ctx: &Context| ctx.culture().name),
    );
    for (header, expected) in [
        ("fr;q=0.8,en;q=0.4", "fr"),
        ("FR-ca", "fr-CA"),
        ("de;q=0,fr;q=0.333", "fr"),
        ("fr;q=garbage,en;q=0.5", "en"),
        ("de;q=1.001,en;q=0.5", "en"),
        ("fr;q=NaN", "en"),
        ("fr;q=0.5,de;q=0.5", "fr"),
        ("zz;q=1,fr;q=0.8", "en"),
        ("fr;q=0.1234", "en"),
    ] {
        browser
            .get("/")
            .header("accept-language", header)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
    browser
        .get("/")
        .header("accept-language", "zz")
        .cookie("CurrentCulture", "de")
        .send()
        .await
        .unwrap()
        .assert_body("de");
    browser
        .get("/")
        .header("cookie", "CurrentCulture=fr; CurrentCulture=de")
        .send()
        .await
        .unwrap()
        .assert_body("en");
}
#[tokio::test]
async fn opt_in_path_culture_preserves_base_query_and_original_uri_through_negotiation() {
    let app = Nancy::new("/")
        .cultures(cultures().path_culture())
        .routing_config(RouteConfiguration {
            application_base: "/app".into(),
            ..Default::default()
        })
        .get("/hello", |ctx: &Context| {
            format!(
                "{}|{}|{}",
                ctx.culture().name,
                ctx.path(),
                ctx.query.get("name").unwrap_or("")
            )
        })
        .get("/data", |ctx: &Context| {
            assert_eq!(ctx.original_uri().path(), "/app/fr/data.json");
            negotiate(ctx.culture().name)
        });
    let browser = Browser::new(app);
    browser
        .get("/app/fr/hello?name=Nancy")
        .send()
        .await
        .unwrap()
        .assert_body("fr|/app/hello|Nancy");
    browser
        .get("/app/fr/data.json")
        .send()
        .await
        .unwrap()
        .assert_body("\"fr\"");
    browser
        .get("/appfr/hello")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    browser
        .get("/app/zz/hello")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    Browser::new(
        Nancy::new("/")
            .cultures(cultures())
            .get("/hello", || "hello"),
    )
    .get("/fr/hello")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::NOT_FOUND);
}
#[tokio::test]
async fn custom_culture_conventions_and_explicit_source_order_are_isolated() {
    let config = cultures()
        .sources([
            CultureSource::Cookie,
            CultureSource::Header,
            CultureSource::Default,
        ])
        .unwrap()
        .convention("override", |ctx: &Context| {
            Ok(ctx.header("x-culture").map(str::to_owned))
        })
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .cultures(config)
            .get("/", |ctx: &Context| ctx.culture().name),
    );
    browser
        .get("/")
        .cookie("CurrentCulture", "fr")
        .header("accept-language", "de")
        .send()
        .await
        .unwrap()
        .assert_body("fr");
    browser
        .get("/")
        .cookie("CurrentCulture", "fr")
        .header("x-culture", "fr-CA")
        .send()
        .await
        .unwrap()
        .assert_body("fr-CA");
}
#[test]
fn invalid_cultures_defaults_and_conventions_are_rejected() {
    for culture in ["", "../fr", "en_US", "fr\n", "1n", "fr--CA"] {
        assert!(Cultures::new([culture], culture).is_err());
    }
    assert!(Cultures::new(Vec::<String>::new(), "en").is_err());
    assert!(Cultures::new(["fr"], "en").is_err());
    assert!(cultures().sources([]).is_err());
    assert!(
        cultures()
            .sources([CultureSource::Header, CultureSource::Header])
            .is_err()
    );
    assert!(
        cultures()
            .formatting("zz", CultureFormatting::default())
            .is_err()
    );
}
#[tokio::test]
async fn malformed_culture_forms_remain_binding_errors_and_multipart_is_supported() {
    let browser = Browser::new(
        Nancy::new("/")
            .cultures(cultures())
            .post("/", |ctx: &Context| ctx.culture().name),
    );
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("CurrentCulture=%FF")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    browser.request(Method::POST,"/").header("content-type","multipart/form-data; boundary=CULTURE").body("--CULTURE\r\nContent-Disposition: form-data; name=\"CurrentCulture\"\r\n\r\nfr\r\n--CULTURE--\r\n").send().await.unwrap().assert_body("fr");
}
