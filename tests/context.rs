use http_body_util::BodyExt;
use hyper::Request;
use nancyrx::{Context, Nancy, ParameterValue, Parameters, StatusCode};
use tower::ServiceExt;

#[test]
fn missing_null_empty_repeated_and_typed_values_are_distinct() {
    let mut params = Parameters::default();
    params.insert("null", ParameterValue::Null);
    params.insert("empty", "");
    params.insert("number", "42");
    params.append("many", "1");
    params.append("many", "2");
    assert!(!params.contains_key("missing"));
    assert_eq!(params.value("null"), Some(&ParameterValue::Null));
    assert_eq!(params.get("empty"), Some(""));
    assert_eq!(params.parse::<i32>("missing").unwrap(), None);
    assert_eq!(params.parse::<i32>("null").unwrap(), None);
    assert_eq!(params.parse::<i32>("number").unwrap(), Some(42));
    assert!(params.parse::<i32>("empty").is_err());
    assert!(params.parse::<i32>("many").is_err());
    assert_eq!(
        params.parse_all::<u8>("many").unwrap(),
        vec![Some(1), Some(2)]
    );
    params.insert("number", "999999999999999999999999");
    assert!(params.parse::<u8>("number").is_err());
    assert!(params.parse::<bool>("number").is_err());
}

#[tokio::test]
async fn context_preserves_raw_url_query_and_resolved_route() {
    let app = Nancy::new("/api").get("/users/{id}", |ctx: &Context| {
        assert_eq!(ctx.route.pattern, "/api/users/{id}");
        assert_eq!(ctx.route.module_prefix, "/api");
        assert_eq!(ctx.raw_query(), Some("tag=a+word&tag=b%2Bc&empty=&bare"));
        assert_eq!(
            ctx.query.parse_all::<String>("tag").unwrap(),
            vec![Some("a word".into()), Some("b+c".into())]
        );
        assert_eq!(ctx.query.get("empty"), Some(""));
        assert_eq!(ctx.query.get("bare"), Some(""));
        format!(
            "{}:{}",
            ctx.params.parse::<i32>("id").unwrap().unwrap(),
            ctx.path()
        )
    });
    let request = Request::builder()
        .uri("/api/users/42?tag=a+word&tag=b%2Bc&empty=&bare")
        .body(())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(
        response.into_body().collect().await.unwrap().to_bytes(),
        "42:/api/users/42"
    );
}

#[tokio::test]
async fn request_extensions_are_isolated_and_can_override_upstream_values() {
    let app = Nancy::new("/")
        .before(|ctx| {
            assert_eq!(ctx.extension::<String>(), Some("upstream".into()));
            let id = ctx.extension::<u32>().unwrap();
            assert_eq!(ctx.insert(id + 100), None);
            assert_eq!(ctx.insert("local".to_string()), None);
            None::<StatusCode>
        })
        .get("/", |ctx: &Context| {
            assert_eq!(ctx.extension::<String>(), Some("local".into()));
            let id = ctx.extension::<u32>().unwrap();
            assert_eq!(ctx.remove::<u32>(), Some(id));
            assert_eq!(ctx.extension::<u32>(), Some(id - 100));
            id.to_string()
        });
    let mut tasks = Vec::new();
    for id in 0..16u32 {
        let app = app.clone();
        tasks.push(tokio::spawn(async move {
            let mut request = Request::new(());
            request.extensions_mut().insert("upstream".to_string());
            request.extensions_mut().insert(id);
            let response = app.oneshot(request).await.unwrap();
            assert_eq!(
                response.into_body().collect().await.unwrap().to_bytes(),
                (id + 100).to_string()
            );
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
}

#[tokio::test]
async fn unicode_decodes_once_and_handler_can_choose_context_response() {
    let app = Nancy::new("/").get("/{name}", |ctx: &Context| {
        assert_eq!(ctx.param("name"), Some("雪%20"));
        assert_eq!(ctx.query.get("q"), Some("雪%20"));
        assert_eq!(ctx.uri().scheme_str(), Some("https"));
        ctx.set_response(StatusCode::CREATED);
        "discarded"
    });
    let request = Request::builder()
        .uri("https://example.test/%E9%9B%AA%2520?q=%E9%9B%AA%2520")
        .body(())
        .unwrap();
    assert_eq!(
        app.oneshot(request).await.unwrap().status(),
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn explicit_context_response_short_circuits_and_is_request_local() {
    let app = Nancy::new("/")
        .before(|ctx| {
            assert_eq!(ctx.response_status(), None);
            if ctx.header("x-stop").is_some() {
                ctx.set_response(StatusCode::ACCEPTED);
            }
            None::<StatusCode>
        })
        .get("/", || "Proceed");
    let request = Request::builder().header("x-stop", "yes").body(()).unwrap();
    assert_eq!(
        app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::ACCEPTED
    );
    assert_eq!(
        app.oneshot(Request::new(())).await.unwrap().status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn malformed_query_is_rejected_without_running_handlers() {
    let app = Nancy::new("/").get("/", || -> &'static str {
        panic!("invalid query reached handler")
    });
    for uri in ["/?value=%FF", "/?value=%GG", "/?value=%"] {
        let request = Request::builder().uri(uri).body(()).unwrap();
        assert_eq!(
            app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }
}
