use hyper::{Method, Request, body::Bytes};
use nancyrx::{Browser, BrowserError, Context, Nancy, StatusCode, response};
use tower::{ServiceExt, service_fn};

#[derive(Clone)]
struct Greeting(&'static str);

#[tokio::test]
async fn public_client_exercises_complete_stack_with_all_request_inputs() {
    let app = Nancy::new("/").get("/hello/{name}", |ctx: &Context| {
        assert_eq!(ctx.uri().scheme_str(), Some("https"));
        assert_eq!(ctx.header("x-demo"), Some("yes"));
        assert_eq!(ctx.header("cookie"), Some("a=1; b=2"));
        assert_eq!(
            ctx.query.parse_all::<String>("q").unwrap(),
            vec![Some("雪 /+".into()), Some("second".into())]
        );
        response(format!(
            "{} {}",
            ctx.extension::<Greeting>().unwrap().0,
            ctx.params["name"]
        ))
        .header("x-result", "yes")
        .build()
    });
    let stack = service_fn(move |request: Request<Bytes>| {
        assert_eq!(request.body(), &Bytes::from_static(&[0, 255, 1]));
        app.clone().oneshot(request)
    });
    let browser = Browser::new(stack).override_dependency(Greeting("Hi"));
    browser
        .get("/hello/Nancy")
        .secure()
        .header("x-demo", "yes")
        .cookie("a", "1")
        .cookie("b", "2")
        .query("q", "雪 /+")
        .query("q", "second")
        .body(Bytes::from_static(&[0, 255, 1]))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK)
        .assert_body("Hi Nancy")
        .assert_header("x-result", "yes");
}

#[tokio::test]
async fn overrides_are_scoped_and_per_request_values_win() {
    let app = Nancy::new("/").get("/", |ctx: &Context| {
        ctx.extension::<Greeting>()
            .map(|v| v.0)
            .unwrap_or("default")
    });
    let first = Browser::new(app.clone()).override_dependency(Greeting("browser"));
    assert_eq!(
        first
            .get("/")
            .extension(Greeting("request"))
            .send()
            .await
            .unwrap()
            .text()
            .unwrap(),
        "request"
    );
    first.get("/").send().await.unwrap().assert_body("browser");
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("default");
}

#[tokio::test]
async fn missing_method_and_handler_errors_are_http_responses() {
    let browser = Browser::new(Nancy::new("/").get("/", || Err::<String, _>("private")));
    browser
        .get("/missing")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    browser
        .request(Method::POST, "/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::METHOD_NOT_ALLOWED);
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
}

#[tokio::test]
async fn malformed_requests_and_service_errors_remain_explicit() {
    let browser = Browser::new(Nancy::new("/"));
    assert!(matches!(
        browser.get("relative").send().await,
        Err(BrowserError::Input(_))
    ));
    assert!(matches!(
        browser.get("//host/").send().await,
        Err(BrowserError::Input(_))
    ));
    assert!(matches!(
        browser.get("/#fragment").send().await,
        Err(BrowserError::Input(_))
    ));
    assert!(matches!(
        browser.get("/").cookie("bad name", "x").send().await,
        Err(BrowserError::Input(_))
    ));
    assert!(matches!(
        browser.get("/").header("bad name", "x").send().await,
        Err(BrowserError::Build(_))
    ));
    let failing = Browser::new(service_fn(|_: Request<Bytes>| async {
        Err::<nancyrx::Response, _>(std::io::Error::other("failed"))
    }));
    let error = failing.get("/").send().await.unwrap_err();
    assert!(matches!(error, BrowserError::Service(_)));
    assert_eq!(error.to_string(), "service: failed");
}

#[tokio::test]
async fn existing_queries_and_binary_responses_remain_unchanged() {
    let browser = Browser::new(Nancy::new("/").get("/", |ctx: &Context| {
        assert_eq!(ctx.raw_query(), Some("a=%2520&b=a%2Fb"));
        assert_eq!(ctx.uri().scheme_str(), Some("http"));
        vec![255u8]
    }));
    let result = browser
        .get("/?a=%2520")
        .query("b", "a/b")
        .send()
        .await
        .unwrap();
    result.assert_body([255]);
    assert!(result.text().is_err());
}
