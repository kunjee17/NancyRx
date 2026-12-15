use http_body_util::BodyExt;
use hyper::{Request, body::Bytes};
use nancyrx::{HttpLinks, IntoResponse, Nancy, StatusCode, Url, response};
use tower::ServiceExt;

#[tokio::test]
async fn converted_bodies_preserve_bytes_and_content_types() {
    let cases = [
        (
            "hello".into_response(),
            b"hello".to_vec(),
            Some("text/plain; charset=utf-8"),
        ),
        (
            String::from("雪").into_response(),
            "雪".as_bytes().to_vec(),
            Some("text/plain; charset=utf-8"),
        ),
        (
            vec![0, 255, 1].into_response(),
            vec![0, 255, 1],
            Some("application/octet-stream"),
        ),
        (
            Bytes::from_static(b"bytes").into_response(),
            b"bytes".to_vec(),
            Some("application/octet-stream"),
        ),
        (().into_response(), vec![], None),
        (StatusCode::ACCEPTED.into_response(), vec![], None),
    ];
    for (response, bytes, content_type) in cases {
        assert_eq!(
            response
                .headers()
                .get("content-type")
                .map(|v| v.to_str().unwrap()),
            content_type
        );
        assert_eq!(
            response.into_body().collect().await.unwrap().to_bytes(),
            bytes
        );
    }
}

#[tokio::test]
async fn fallible_metadata_and_explicit_responses_preserve_repeated_headers() {
    let app = Nancy::new("/").get("/", || {
        response("body")
            .status(201)
            .content_type("text/custom")
            .header("set-cookie", "a=1")
            .header("set-cookie", "b=2")
            .header("x-demo", "yes")
            .build()
    });
    let response = app.oneshot(Request::new(())).await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers()["content-type"], "text/custom");
    assert_eq!(response.headers().get_all("content-type").iter().count(), 1);
    assert_eq!(
        response
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|v| v.to_str().unwrap())
            .collect::<Vec<_>>(),
        ["a=1", "b=2"]
    );
    assert_eq!(response.headers()["x-demo"], "yes");
    assert_eq!(
        response.into_body().collect().await.unwrap().to_bytes(),
        "body"
    );
    assert!(nancyrx::response("x").status(99).build().is_err());
    assert!(
        nancyrx::response("x")
            .header("bad name", "x")
            .build()
            .is_err()
    );
    assert!(
        nancyrx::response("x")
            .header("x", "a\r\nb")
            .build()
            .is_err()
    );
}

#[tokio::test]
async fn failed_results_become_empty_500_without_exposing_errors() {
    let app = Nancy::new("/").get("/", || Err::<String, _>("secret"));
    let result = app.oneshot(Request::new(())).await.unwrap();
    assert_eq!(result.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        result
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .is_empty()
    );
}

#[tokio::test]
async fn bodyless_statuses_are_sanitized_even_for_explicit_responses() {
    for status in [100, 204, 205, 304] {
        let app = Nancy::new("/").get("/", move || {
            let mut result = "forbidden".into_response();
            *result.status_mut() = StatusCode::from_u16(status).unwrap();
            result
                .headers_mut()
                .insert("content-length", "9".parse().unwrap());
            result
                .headers_mut()
                .insert("transfer-encoding", "chunked".parse().unwrap());
            result
        });
        let result = app.oneshot(Request::new(())).await.unwrap();
        assert!(!result.headers().contains_key("transfer-encoding"));
        match status {
            304 => assert_eq!(result.headers()["content-length"], "9"),
            205 => assert_eq!(result.headers()["content-length"], "0"),
            _ => assert!(!result.headers().contains_key("content-length")),
        };
        assert!(
            result
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .is_empty()
        );
        let built = response("ignored").status(status).build().unwrap();
        assert!(
            built
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .is_empty()
        );
    }
}

#[test]
fn application_base_and_url_encoding_match_golden_examples() {
    let url = Url::new("/app/").unwrap();
    for (input, expected) in [
        ("~/users", "/app/users"),
        ("/users", "/users"),
        ("users", "users"),
        ("https://example.test/u", "https://example.test/u"),
        ("", ""),
    ] {
        assert_eq!(url.expand(input), expected);
    }
    assert_eq!(Url::new("").unwrap().expand("~/users"), "/users");
    assert_eq!(
        url.route("~/users/{id}", &[("id", "雪/a %")]).unwrap(),
        "/app/users/%E9%9B%AA%2Fa%20%25"
    );
    for template in ["/{missing}", "/{id", "/}"] {
        assert!(url.route(template, &[]).is_err());
    }
    for base in [
        "relative",
        "//host",
        "/bad?query",
        "/bad#fragment",
        "/bad\n",
    ] {
        assert!(Url::new(base).is_err());
    }
}

#[test]
fn links_have_deterministic_escaped_parameters_and_reject_injection() {
    let links = HttpLinks::new()
        .add(
            "/app/users?page=2",
            "next",
            &[("type", "text/html"), ("title", "say \"hi\"\\")],
        )
        .unwrap()
        .add("https://example.test/", "home", &[])
        .unwrap();
    assert_eq!(
        links.to_string(),
        "</app/users?page=2>; rel=\"next\"; title=\"say \\\"hi\\\"\\\\\"; type=\"text/html\", <https://example.test/>; rel=\"home\""
    );
    for target in ["", "/a>b", "/a\r\nb", "/a b"] {
        assert!(HttpLinks::new().add(target, "next", &[]).is_err());
    }
    assert!(HttpLinks::new().add("/", "bad\n", &[]).is_err());
    for params in [
        &[("rel", "next")][..],
        &[("bad name", "x")][..],
        &[("title", "a"), ("TITLE", "b")][..],
    ] {
        assert!(HttpLinks::new().add("/", "next", params).is_err());
    }
    assert_eq!(HttpLinks::new().to_string(), "");
}
