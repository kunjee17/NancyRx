use nancyrx::{Browser, Context, MetadataModule, Nancy};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Debug, PartialEq)]
struct Docs(String);
#[derive(Clone, Debug, PartialEq)]
struct Tag(&'static str);

#[tokio::test]
async fn metadata_modules_match_route_names_once_without_invoking_handlers() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let builds = Arc::new(AtomicUsize::new(0));
    let factory_count = builds.clone();
    let app = Nancy::new("/api")
        .named("users")
        .get("/users/{id?current}", move |ctx: &Context| {
            count.fetch_add(1, Ordering::Relaxed);
            assert_eq!(ctx.route.name.as_deref(), Some("users.show"));
            assert_eq!(ctx.route.metadata.get::<Tag>(), Some(&Tag("public")));
            assert_eq!(
                ctx.route.metadata.get::<Docs>().unwrap().0,
                "GET /api/users/{id?current}"
            );
            ctx.params["id"].clone()
        })
        .route_name("users.show")
        .route_description("Show a user")
        .route_metadata(Tag("public"))
        .get("/health", || "healthy")
        .route_name("health")
        .metadata_module(
            MetadataModule::new("users")
                .describe("users.show", move |route| {
                    factory_count.fetch_add(1, Ordering::Relaxed);
                    Docs(route.trace_name())
                })
                .describe("missing", |_| -> Docs {
                    panic!("unmatched metadata factory")
                }),
        );
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(app.routes().len(), 2);
    assert_eq!(app.route_cache().len(), 3);
    let route = app.route_by_name("users", "users.show").unwrap();
    assert_eq!(route.description.as_deref(), Some("Show a user"));
    assert_eq!(route.module_prefix, "/api");
    assert_eq!(app.route_by_id(route.id).unwrap().name, route.name);
    assert!(route.id.value() > 0);
    assert!(
        !app.route_by_name("users", "health")
            .unwrap()
            .metadata
            .has::<Docs>()
    );
    assert!(app.route_by_name("users", "missing").is_none());
    let browser = Browser::new(app);
    browser
        .get("/api/users")
        .send()
        .await
        .unwrap()
        .assert_body("current");
    browser
        .get("/api/users/42")
        .send()
        .await
        .unwrap()
        .assert_body("42");
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn instrumentation_uses_normalized_templates_instead_of_request_values() {
    let traces = Arc::new(Mutex::new(Vec::new()));
    let sink = traces.clone();
    let app = Nancy::new("/api").get("//users/{id}/", move |ctx: &Context| {
        sink.lock().unwrap().push(ctx.route.trace_name());
        "ok"
    });
    let browser = Browser::new(app);
    for path in ["/api/users/42", "/API/users/999/"] {
        browser.get(path).send().await.unwrap().assert_body("ok");
    }
    assert_eq!(
        *traces.lock().unwrap(),
        ["GET /api/users/{id}", "GET /api/users/{id}"]
    );
}

#[test]
fn metadata_is_scoped_by_module_and_snapshots_remain_unchanged() {
    let app = Nancy::new("/")
        .include(
            Nancy::new("/a")
                .named("a")
                .get("/{id}", || "a")
                .route_name("show"),
        )
        .include(
            Nancy::new("/b")
                .named("b")
                .get("/{id}", || "b")
                .route_name("show"),
        )
        .metadata_module(MetadataModule::new("a").describe("show", |_| 1u32));
    let snapshot = app.route_cache();
    let extended = app
        .clone()
        .metadata_module(MetadataModule::new("b").describe("show", |_| 2u32));
    assert_eq!(
        app.route_by_name("a", "show")
            .unwrap()
            .metadata
            .get::<u32>(),
        Some(&1)
    );
    assert!(
        !app.route_by_name("b", "show")
            .unwrap()
            .metadata
            .has::<u32>()
    );
    assert_eq!(
        extended
            .route_by_name("b", "show")
            .unwrap()
            .metadata
            .get::<u32>(),
        Some(&2)
    );
    assert_ne!(snapshot.id(), extended.route_cache().id());
    assert!(
        !snapshot
            .descriptions()
            .iter()
            .find(|r| r.module_identity.as_deref() == Some("b"))
            .unwrap()
            .metadata
            .has::<u32>()
    );
}

#[test]
fn conflicting_names_and_metadata_registrations_fail_at_startup() {
    assert!(std::panic::catch_unwind(|| Nancy::new("/").route_name("missing")).is_err());
    assert!(std::panic::catch_unwind(|| Nancy::new("/").get("/", || "a").route_name("")).is_err());
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/")
            .get("/a", || "a")
            .route_name("same")
            .get("/b", || "b")
            .route_name("same"))
        .is_err()
    );
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/")
            .get("/", || "a")
            .route_metadata(1u32)
            .route_metadata(2u32))
        .is_err()
    );
    assert!(
        std::panic::catch_unwind(|| MetadataModule::new("root")
            .describe("same", |_| 1u32)
            .describe("same", |_| 2u32))
        .is_err()
    );
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/")
            .named("root")
            .get("/", || "a")
            .route_name("show")
            .route_metadata(1u32)
            .metadata_module(MetadataModule::new("root").describe("show", |_| 2u32)))
        .is_err()
    );
}

#[tokio::test]
async fn conditional_routes_remain_distinct_in_inventory_and_resolved_metadata() {
    let app = Nancy::new("/")
        .named("root")
        .get_when(
            "/{id}",
            |ctx| ctx.header("x-choice") == Some("first"),
            |ctx: &Context| ctx.route.name.clone().unwrap(),
        )
        .route_name("first")
        .get_when(
            "/{id}",
            |ctx| ctx.header("x-choice") == Some("second"),
            |ctx: &Context| ctx.route.name.clone().unwrap(),
        )
        .route_name("second");
    let routes = app.routes();
    assert_eq!(routes.len(), 2);
    assert_ne!(routes[0].id, routes[1].id);
    let browser = Browser::new(app);
    for name in ["first", "second"] {
        browser
            .get("/42")
            .header("x-choice", name)
            .send()
            .await
            .unwrap()
            .assert_body(name);
    }
}

#[cfg(feature = "macros")]
#[tokio::test]
async fn optional_macro_composes_with_route_and_module_metadata() {
    let app = nancyrx::nancy! { "/" {get "/" => |ctx|ctx.route.metadata.get::<Tag>().unwrap().0;} }
        .named("macro")
        .route_name("hello")
        .route_metadata(Tag("macro metadata"));
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("macro metadata");
}
