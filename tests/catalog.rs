use nancyrx::{Browser, Context, ModuleCatalog, Nancy, StatusCode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[test]
fn identity_route_inventory_and_stable_replacement() {
    let catalog = ModuleCatalog::new()
        .register("first", || Nancy::new("/shared").get("/a", || "a"))
        .register("second", || Nancy::new("/shared").get("/b", || "b"))
        .replace("first", || Nancy::new("/shared").get("/c", || "c"));
    assert_eq!(
        catalog.identities().collect::<Vec<_>>(),
        ["first", "second"]
    );
    let app = catalog.build();
    let routes = app.routes();
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[0].pattern, "/shared/b");
    assert_eq!(routes[0].module_identity.as_deref(), Some("second"));
    assert_eq!(routes[1].module_identity.as_deref(), Some("first"));
}

#[test]
fn invalid_and_duplicate_declarations_have_actionable_diagnostics() {
    for id in ["", "has spaces", "bad/id"] {
        assert!(
            std::panic::catch_unwind(|| ModuleCatalog::new().register(id, || Nancy::new("/")))
                .is_err()
        );
    }
    assert!(
        std::panic::catch_unwind(|| ModuleCatalog::new()
            .register("same", || Nancy::new("/"))
            .register("same", || Nancy::new("/")))
        .is_err()
    );
    assert!(
        std::panic::catch_unwind(|| ModuleCatalog::new().replace("missing", || Nancy::new("/")))
            .is_err()
    );
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/")
            .include(Nancy::new("/a").named("same"))
            .include(Nancy::new("/b").named("same")))
        .is_err()
    );
}

#[derive(Clone)]
struct Counter(Arc<Mutex<u32>>);

#[tokio::test]
async fn separate_crate_exports_reusable_catalog_extensions() {
    let catalog = external_module::install(ModuleCatalog::new())
        .register("local", || Nancy::new("/shared").get("/local", || "local"));
    let browser = Browser::new(catalog.build());
    browser
        .get("/shared/health")
        .send()
        .await
        .unwrap()
        .assert_body("external ready");
    browser
        .get("/shared/local")
        .send()
        .await
        .unwrap()
        .assert_body("local");
}

#[tokio::test]
async fn factories_register_once_and_request_state_is_isolated_before_hooks() {
    let registrations = Arc::new(AtomicUsize::new(0));
    let requests = Arc::new(AtomicUsize::new(0));
    let count = registrations.clone();
    let request_count = requests.clone();
    let app = ModuleCatalog::new()
        .register("counter", move || {
            count.fetch_add(1, Ordering::Relaxed);
            Nancy::new("/")
                .before(|ctx| {
                    let counter = ctx.extension::<Counter>().unwrap();
                    *counter.0.lock().unwrap() += 1;
                    None::<StatusCode>
                })
                .get("/", |ctx: &Context| {
                    ctx.extension::<Counter>()
                        .unwrap()
                        .0
                        .lock()
                        .unwrap()
                        .to_string()
                })
                .state(move || {
                    request_count.fetch_add(1, Ordering::Relaxed);
                    Counter(Arc::new(Mutex::new(0)))
                })
        })
        .build();
    let mut tasks = Vec::new();
    assert_eq!(app.routes().len(), 1);
    assert_eq!(requests.load(Ordering::Relaxed), 0);
    for _ in 0..16 {
        let app = app.clone();
        tasks.push(tokio::spawn(async move {
            Browser::new(app)
                .get("/")
                .send()
                .await
                .unwrap()
                .assert_body("1");
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(registrations.load(Ordering::Relaxed), 1);
    assert_eq!(requests.load(Ordering::Relaxed), 16);
    Browser::new(app)
        .override_dependency(Counter(Arc::new(Mutex::new(40))))
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("41");
    assert_eq!(requests.load(Ordering::Relaxed), 16);
}

#[tokio::test]
async fn state_factories_remain_scoped_to_direct_module_routes() {
    let app = Nancy::new("/")
        .get("/", |ctx: &Context| {
            ctx.extension::<u32>().unwrap().to_string()
        })
        .include(Nancy::new("/child").get("/", |ctx: &Context| {
            assert!(ctx.extension::<u32>().is_none());
            "child"
        }))
        .state(|| 42u32)
        .named("root");
    let browser = Browser::new(app);
    browser.get("/").send().await.unwrap().assert_body("42");
    browser
        .get("/child/")
        .send()
        .await
        .unwrap()
        .assert_body("child");
}
