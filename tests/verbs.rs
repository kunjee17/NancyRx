use hyper::Method;
use nancyrx::{Browser, Context, Nancy, StatusCode};

#[tokio::test]
async fn all_verbs_register_at_root_and_module_prefixes() {
    for prefix in ["/", "/api/"] {
        let app = Nancy::new(prefix)
            .explicit_head_routing(true)
            .get("/", || "GET")
            .post("/", || "POST")
            .put("/", || "PUT")
            .patch("/", || "PATCH")
            .delete("/", || "DELETE")
            .head("/", || "HEAD")
            .options("/", || "OPTIONS");
        let path = if prefix == "/" {
            "/?q=yes"
        } else {
            "/api/?q=yes"
        };
        let browser = Browser::new(app);
        for method in [
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::HEAD,
            Method::OPTIONS,
        ] {
            browser
                .request(method.clone(), path)
                .send()
                .await
                .unwrap()
                .assert_status(StatusCode::OK)
                .assert_body(if method == Method::HEAD {
                    ""
                } else {
                    method.as_str()
                });
        }
    }
}

#[tokio::test]
async fn modules_share_paths_across_methods_without_sharing_hooks() {
    let app = Nancy::new("/api")
        .get("/{id}", |ctx: &Context| format!("GET {}", ctx.params["id"]))
        .include(
            Nancy::new("/api")
                .post("/fixed", || "POST fixed")
                .before(|ctx| {
                    assert_eq!(ctx.method(), &Method::POST);
                    None::<StatusCode>
                }),
        );
    let browser = Browser::new(app);
    browser
        .get("/api/fixed")
        .send()
        .await
        .unwrap()
        .assert_body("GET fixed");
    browser
        .request(Method::POST, "/api/fixed")
        .send()
        .await
        .unwrap()
        .assert_body("POST fixed");
    browser
        .request(Method::DELETE, "/api/fixed")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::METHOD_NOT_ALLOWED)
        .assert_header("allow", "GET, POST");
    browser
        .request(Method::POST, "/missing")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
}

#[test]
fn duplicate_validation_and_inventory_include_method() {
    let app = Nancy::new("/").get("/", || "GET").post("/", || "POST");
    assert_eq!(app.routes().len(), 2);
    assert_eq!(app.routes()[0].method, Method::GET);
    assert_eq!(app.routes()[1].method, Method::POST);
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/").post("/", || "a").post("/", || "b")).is_err()
    );
}

#[cfg(feature = "macros")]
#[tokio::test]
async fn optional_macro_registers_every_verb_with_or_without_context() {
    let app = nancyrx::nancy! { "/" {
        get "/" => "GET";
        post "/" => |ctx| ctx.method().to_string();
        put "/" => "PUT";
        patch "/" => "PATCH";
        delete "/" => "DELETE";
        head "/" => "HEAD";
        options "/" => "OPTIONS";
    }};
    let browser = Browser::new(app.explicit_head_routing(true));
    for method in [
        Method::GET,
        Method::POST,
        Method::PUT,
        Method::PATCH,
        Method::DELETE,
        Method::HEAD,
        Method::OPTIONS,
    ] {
        browser
            .request(method.clone(), "/")
            .send()
            .await
            .unwrap()
            .assert_body(if method == Method::HEAD {
                ""
            } else {
                method.as_str()
            });
    }
}
