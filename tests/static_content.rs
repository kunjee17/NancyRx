#[path = "support/resources.rs"]
mod support;
use hyper::body::Bytes;
use nancyrx::{
    Browser, Favicon, IntoResponse, Method, Nancy, Pipeline, RouteConfiguration, StaticContent,
    StatusCode,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn filesystem_path_policy_does_not_intercept_unrelated_dynamic_route_values() {
    let tree = Scratch::new();
    let browser = Browser::new(
        Nancy::new("/")
            .static_content(StaticContent::new(tree.root()))
            .unwrap()
            .get("/dynamic/{value}", |ctx: &nancyrx::Context| {
                ctx.param("value").unwrap().to_owned()
            })
            .get("/Contention/{value}", |ctx: &nancyrx::Context| {
                ctx.param("value").unwrap().to_owned()
            }),
    );
    for prefix in ["dynamic", "Contention"] {
        browser
            .get(&format!("/{prefix}/100%25"))
            .send()
            .await
            .unwrap()
            .assert_body("100%");
    }
}
use support::Scratch;
#[tokio::test]
async fn default_remapped_single_file_and_extensionless_assets_have_correct_metadata() {
    let tree = Scratch::new();
    tree.write("Content/site.css", b"body{}");
    tree.write("public/nested/a.txt", b"nested");
    tree.write("public/LICENSE", b"license");
    tree.write("top.json", b"{}");
    let content = StaticContent::new(tree.root())
        .directory("/assets", "public", ["txt", ""])
        .unwrap()
        .file("/metadata", "top.json")
        .unwrap();
    let browser = Browser::new(Nancy::new("/").static_content(content).unwrap());
    browser
        .get("/Content/site.css")
        .send()
        .await
        .unwrap()
        .assert_body("body{}")
        .assert_header("content-type", "text/css")
        .assert_header("content-length", "6")
        .assert_header("x-content-type-options", "nosniff");
    browser
        .get("/assets/nested/a.txt")
        .send()
        .await
        .unwrap()
        .assert_body("nested");
    browser
        .get("/assets/LICENSE")
        .send()
        .await
        .unwrap()
        .assert_body("license")
        .assert_header("content-type", "application/octet-stream");
    browser
        .get("/metadata")
        .send()
        .await
        .unwrap()
        .assert_body("{}")
        .assert_header("content-type", "application/json");
    browser
        .request(Method::HEAD, "/Content/site.css")
        .send()
        .await
        .unwrap()
        .assert_body("")
        .assert_header("content-length", "6");
    browser
        .request(Method::POST, "/Content/site.css")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    for path in [
        "/assets/nested/a.json",
        "/assets/missing.txt",
        "/Contention/site.css",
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
async fn conditional_files_and_embedded_assets_share_cache_semantics() {
    let tree = Scratch::new();
    tree.write("Content/a.txt", b"asset");
    let content = StaticContent::new(tree.root())
        .embedded(
            "/pkg",
            vec![("data.bin".into(), Bytes::from_static(&[0, 1, 255]))],
        )
        .unwrap();
    let browser = Browser::new(Nancy::new("/").static_content(content).unwrap());
    for path in ["/Content/a.txt", "/pkg/data.bin"] {
        let first = browser.get(path).send().await.unwrap();
        let etag = first.headers["etag"].to_str().unwrap();
        browser
            .get(path)
            .header("if-none-match", etag)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::NOT_MODIFIED)
            .assert_body("");
        browser
            .get(path)
            .header("if-none-match", "\"different\"")
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::OK);
    }
    let first = browser.get("/Content/a.txt").send().await.unwrap();
    browser
        .get("/Content/a.txt")
        .header(
            "if-modified-since",
            first.headers["last-modified"].to_str().unwrap(),
        )
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_MODIFIED);
    browser
        .get("/pkg/data.bin")
        .send()
        .await
        .unwrap()
        .assert_body([0, 1, 255]);
}
#[tokio::test]
async fn successful_static_selection_bypasses_hooks_while_missing_assets_reach_normal_routes() {
    let tree = Scratch::new();
    tree.write("Content/a.txt", b"public");
    let calls = Arc::new(AtomicUsize::new(0));
    let before = calls.clone();
    let after = calls.clone();
    let pipeline = Pipeline::new()
        .before("before", move |_| {
            before.fetch_add(1, Ordering::SeqCst);
            None::<nancyrx::Response>
        })
        .unwrap()
        .after("after", move |_, _| {
            after.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    let content = StaticContent::new(tree.root())
        .convention("custom", |ctx| {
            Ok((ctx.path() == "/virtual").then(|| "virtual".into_response()))
        })
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .static_content(content)
            .unwrap()
            .global_pipeline(pipeline)
            .get("/Content/missing", || "route"),
    );
    browser
        .get("/Content/a.txt")
        .send()
        .await
        .unwrap()
        .assert_body("public");
    browser
        .get("/virtual")
        .send()
        .await
        .unwrap()
        .assert_body("virtual");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    browser
        .get("/Content/missing")
        .send()
        .await
        .unwrap()
        .assert_body("route");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}
#[tokio::test]
async fn static_paths_obey_application_base_and_reject_traversal() {
    let tree = Scratch::new();
    tree.write("Content/a.txt", b"safe");
    tree.write("secret.txt", b"private");
    let browser = Browser::new(
        Nancy::new("/")
            .routing_config(RouteConfiguration {
                application_base: "/app".into(),
                ..Default::default()
            })
            .static_content(StaticContent::new(tree.root()))
            .unwrap(),
    );
    browser
        .get("/app/Content/a.txt")
        .send()
        .await
        .unwrap()
        .assert_body("safe");
    browser
        .get("/Content/a.txt")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
    for path in [
        "/app/Content/../secret.txt",
        "/app/Content/%2e%2e/secret.txt",
        "/app/Content/%252e%252e/secret.txt",
        "/app/Content/a%5cb.txt",
        "/app/Content/%00",
        "/app/Content/%FF",
    ] {
        let response = browser.get(path).send().await.unwrap();
        assert_ne!(response.status, StatusCode::OK, "{path}");
        assert!(!response.text().unwrap().contains("private"));
    }
}
#[cfg(unix)]
#[tokio::test]
async fn static_files_do_not_follow_symlinks_into_private_siblings() {
    let tree = Scratch::new();
    tree.write("Content/a.txt", b"public");
    tree.write("private.txt", b"private");
    std::os::unix::fs::symlink("../private.txt", tree.0.join("Content/alias.txt")).unwrap();
    Browser::new(
        Nancy::new("/")
            .static_content(StaticContent::new(tree.root()))
            .unwrap(),
    )
    .get("/Content/alias.txt")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::FORBIDDEN)
    .assert_body("");
}
#[test]
fn invalid_root_mappings_duplicates_extensions_and_headers_fail_during_configuration() {
    let tree = Scratch::new();
    for path in ["", "/", ".", "../outside", "a\\b"] {
        assert!(
            StaticContent::new(tree.root())
                .directory("/public", path, ["txt"])
                .is_err()
        );
    }
    assert!(
        StaticContent::new(tree.root())
            .file("/file", "../private")
            .is_err()
    );
    assert!(
        StaticContent::new(tree.root())
            .directory("/Content", "public", ["txt"])
            .is_err()
    );
    assert!(
        StaticContent::new(tree.root())
            .directory("/public", "public", ["bad/extension"])
            .is_err()
    );
    assert!(StaticContent::empty().file("/file", "safe").is_err());
    assert!(
        StaticContent::empty()
            .embedded("/pkg", vec![("../file".into(), Bytes::new())])
            .is_err()
    );
    assert!(
        StaticContent::empty()
            .cache_control("public\r\nInjected: true")
            .is_err()
    );
}
#[tokio::test]
async fn favicon_discovery_custom_disabled_conflicts_and_global_after_are_explicit() {
    let tree = Scratch::new();
    tree.write("favicon.ico", b"discovered");
    let after = Pipeline::new()
        .after("stamp", |_, response| {
            response
                .headers_mut()
                .insert("x-after", "yes".parse().unwrap());
        })
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .static_content(StaticContent::new(tree.root()))
            .unwrap()
            .global_pipeline(after),
    );
    browser
        .get("/favicon.ico")
        .send()
        .await
        .unwrap()
        .assert_body("discovered")
        .assert_header("x-after", "yes");
    let disabled = Browser::new(
        Nancy::new("/")
            .static_content(StaticContent::empty().favicon(Favicon::Disabled))
            .unwrap()
            .get("/favicon.ico", || "route"),
    );
    disabled
        .get("/favicon.ico")
        .send()
        .await
        .unwrap()
        .assert_body("route");
    let custom = StaticContent::empty().favicon(Favicon::Bytes(
        Bytes::from_static(b"custom"),
        "image/png".into(),
    ));
    Browser::new(Nancy::new("/").static_content(custom).unwrap())
        .get("/favicon.ico")
        .send()
        .await
        .unwrap()
        .assert_body("custom")
        .assert_header("content-type", "image/png");
    let embedded = StaticContent::empty()
        .embedded(
            "/pkg",
            vec![("icons/favicon.png".into(), Bytes::from_static(b"packaged"))],
        )
        .unwrap();
    Browser::new(Nancy::new("/").static_content(embedded).unwrap())
        .get("/favicon.ico")
        .send()
        .await
        .unwrap()
        .assert_body("packaged");
    let conflicting = StaticContent::empty()
        .embedded(
            "/pkg",
            vec![
                ("a/favicon.ico".into(), Bytes::new()),
                ("b/favicon.ico".into(), Bytes::new()),
            ],
        )
        .unwrap();
    assert!(Nancy::new("/").static_content(conflicting).is_err());
    assert!(
        Nancy::new("/")
            .static_content(
                StaticContent::new(tree.root()).favicon(Favicon::Resource("missing.ico".into()))
            )
            .is_err()
    );
    let default = Browser::new(
        Nancy::new("/")
            .static_content(StaticContent::empty())
            .unwrap(),
    )
    .get("/favicon.ico")
    .send()
    .await
    .unwrap();
    assert_eq!(&default.body[..4], &[0, 0, 1, 0]);
}
