use nancyrx::{Browser, Context, Method, Nancy, StatusCode, response};

#[tokio::test]
async fn head_maps_to_get_preserving_status_headers_and_representation_length() {
    let app = Nancy::new("/").get("/", |ctx: &Context| {
        assert_eq!(ctx.route.method, Method::GET);
        response("Hello 雪")
            .status(202)
            .header("x-original-method", ctx.method().as_str())
            .build()
    });
    let browser = Browser::new(app);
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::ACCEPTED)
        .assert_body("Hello 雪");
    browser
        .request(Method::HEAD, "/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::ACCEPTED)
        .assert_body("")
        .assert_header("content-length", "9")
        .assert_header("content-type", "text/plain; charset=utf-8")
        .assert_header("x-original-method", "HEAD");
}

#[tokio::test]
async fn explicit_head_is_configurable_and_has_no_get_fallback_in_explicit_mode() {
    let app = Nancy::new("/")
        .get("/", || response("get").header("x-handler", "get").build())
        .head("/", || {
            response("head")
                .status(201)
                .header("x-handler", "head")
                .header("content-length", "20")
                .build()
        });
    Browser::new(app.clone())
        .request(Method::HEAD, "/")
        .send()
        .await
        .unwrap()
        .assert_header("x-handler", "get")
        .assert_body("");
    Browser::new(app.explicit_head_routing(true))
        .request(Method::HEAD, "/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::CREATED)
        .assert_header("x-handler", "head")
        .assert_header("content-length", "20")
        .assert_body("");
    Browser::new(
        Nancy::new("/")
            .explicit_head_routing(true)
            .get("/", || "get"),
    )
    .request(Method::HEAD, "/")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::METHOD_NOT_ALLOWED)
    .assert_header("allow", "GET")
    .assert_body("");
}

#[tokio::test]
async fn options_and_405_advertise_sorted_declared_methods_across_modules() {
    let browser = Browser::new(
        Nancy::new("/").get("/items/{id}", || "get").include(
            Nancy::new("/items")
                .post("/{id}", || "post")
                .delete("/{id}", || "delete"),
        ),
    );
    browser
        .request(Method::OPTIONS, "/items/7")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK)
        .assert_header("allow", "DELETE, GET, POST")
        .assert_body("");
    browser
        .request(Method::PATCH, "/items/7")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::METHOD_NOT_ALLOWED)
        .assert_header("allow", "DELETE, GET, POST");
    browser
        .request(Method::OPTIONS, "/missing")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::OK)
        .assert_header("allow", "")
        .assert_body("");
}

#[tokio::test]
async fn explicit_options_wins_and_method_not_allowed_can_be_disabled() {
    let browser = Browser::new(Nancy::new("/").get("/", || "get").options("/", || {
        response("options")
            .status(202)
            .header("allow", "CUSTOM")
            .build()
    }));
    browser
        .request(Method::OPTIONS, "/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::ACCEPTED)
        .assert_body("options")
        .assert_header("allow", "CUSTOM");
    let browser = Browser::new(
        Nancy::new("/")
            .disable_method_not_allowed_responses(true)
            .post("/", || "post"),
    );
    let result = browser.get("/").send().await.unwrap();
    result.assert_status(StatusCode::NOT_FOUND);
    assert!(!result.headers.contains_key("allow"));
    browser
        .request(Method::HEAD, "/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND)
        .assert_body("");
}

#[tokio::test]
async fn head_errors_and_bodyless_statuses_never_emit_a_body() {
    let browser = Browser::new(
        Nancy::new("/")
            .get("/empty", || StatusCode::NO_CONTENT)
            .get_when("/failure", |_| Err::<bool, _>("secret"), || "not run"),
    );
    for (path, status) in [
        ("/missing", StatusCode::NOT_FOUND),
        ("/failure", StatusCode::INTERNAL_SERVER_ERROR),
        ("/empty", StatusCode::NO_CONTENT),
    ] {
        let result = browser.request(Method::HEAD, path).send().await.unwrap();
        result.assert_status(status).assert_body("");
        if status == StatusCode::NO_CONTENT {
            assert!(!result.headers.contains_key("content-length"));
        }
    }
}

#[tokio::test]
async fn native_head_has_metadata_and_no_wire_body() {
    use std::io::{Read, Write};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(nancyrx::serve(
        listener,
        Nancy::new("/").get("/", || "Hello"),
    ));
    let response = tokio::task::spawn_blocking(move || {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(b"HEAD / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    })
    .await;
    server.abort();
    let _ = server.await;
    let response = response.unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(response.contains("content-length: 5\r\n"));
    assert!(response.ends_with("\r\n\r\n"));
}
