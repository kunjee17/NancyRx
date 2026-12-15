use nancyrx::{
    Browser, Context, Dependencies, DependencyError, DependencyResolver, DependencyScope,
    DependencyValue, Nancy, StatusCode,
};
use std::{
    any::TypeId,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
struct Singleton(usize);
struct Scoped(usize);
struct Transient(usize);
#[tokio::test]
async fn lifetimes_preserve_identity_and_isolate_concurrent_requests() {
    let singleton = Arc::new(AtomicUsize::new(0));
    let scoped = Arc::new(AtomicUsize::new(0));
    let transient = Arc::new(AtomicUsize::new(0));
    let (s, r, t) = (singleton.clone(), scoped.clone(), transient.clone());
    let dependencies = Dependencies::builder()
        .singleton::<Singleton>(move |_| Ok(Singleton(s.fetch_add(1, Ordering::SeqCst))))
        .unwrap()
        .scoped::<Scoped>(move |_| Ok(Scoped(r.fetch_add(1, Ordering::SeqCst))))
        .unwrap()
        .transient::<Transient>(move |_| Ok(Transient(t.fetch_add(1, Ordering::SeqCst))))
        .unwrap()
        .build();
    let app = Nancy::new("/")
        .dependencies(dependencies)
        .get("/", |ctx: &Context| {
            assert_eq!(ctx.resolve::<Singleton>().unwrap().0, 0);
            let a = ctx.resolve::<Scoped>().unwrap();
            let b = ctx.resolve::<Scoped>().unwrap();
            assert!(Arc::ptr_eq(&a, &b));
            let x = ctx.resolve::<Transient>().unwrap();
            let y = ctx.resolve::<Transient>().unwrap();
            assert!(!Arc::ptr_eq(&x, &y));
            assert_ne!(x.0, y.0);
            a.0.to_string()
        });
    let mut tasks = Vec::new();
    for _ in 0..16 {
        let app = app.clone();
        tasks.push(tokio::spawn(async move {
            Browser::new(app)
                .get("/")
                .send()
                .await
                .unwrap()
                .text()
                .unwrap()
                .parse::<usize>()
                .unwrap()
        }));
    }
    let mut ids = Vec::new();
    for task in tasks {
        ids.push(task.await.unwrap());
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 16);
    assert_eq!(singleton.load(Ordering::SeqCst), 1);
    assert_eq!(scoped.load(Ordering::SeqCst), 16);
    assert_eq!(transient.load(Ordering::SeqCst), 32);
}
#[tokio::test]
async fn request_and_registration_overrides_are_explicit_and_do_not_poison_singletons() {
    let dependencies = Dependencies::builder()
        .value(Arc::new(Singleton(1)))
        .unwrap()
        .replace_value(Arc::new(Singleton(2)))
        .unwrap()
        .build();
    let app = Nancy::new("/")
        .dependencies(dependencies)
        .get("/", |ctx: &Context| {
            ctx.resolve::<Singleton>().unwrap().0.to_string()
        });
    Browser::new(app.clone())
        .override_dependency(Arc::new(Singleton(9)))
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("9");
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("2");
    assert!(
        Dependencies::builder()
            .value(Arc::new(1u32))
            .unwrap()
            .value(Arc::new(2u32))
            .is_err()
    );
    assert!(
        Dependencies::builder()
            .replace_value(Arc::new(1u32))
            .is_err()
    );
}
struct Leaf(Arc<Mutex<Vec<&'static str>>>);
impl Drop for Leaf {
    fn drop(&mut self) {
        self.0.lock().unwrap().push("leaf");
    }
}
struct Parent {
    _leaf: Arc<Leaf>,
    events: Arc<Mutex<Vec<&'static str>>>,
}
impl Drop for Parent {
    fn drop(&mut self) {
        self.events.lock().unwrap().push("parent");
    }
}
#[test]
fn request_dependencies_drop_in_reverse_successful_construction_order() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let leaf = events.clone();
    let parent = events.clone();
    let dependencies = Dependencies::builder()
        .scoped::<Leaf>(move |_| Ok(Leaf(leaf.clone())))
        .unwrap()
        .scoped::<Parent>(move |scope| {
            Ok(Parent {
                _leaf: scope.get()?,
                events: parent.clone(),
            })
        })
        .unwrap()
        .build();
    let scope = dependencies.scope();
    let resource = scope.get::<Parent>().unwrap();
    drop(resource);
    assert!(events.lock().unwrap().is_empty());
    drop(scope);
    assert_eq!(*events.lock().unwrap(), ["parent", "leaf"]);
}
#[tokio::test]
async fn errors_cycles_and_captive_request_dependencies_fail_without_business_side_effects() {
    let dependencies = Dependencies::builder()
        .singleton::<Singleton>(|scope| {
            scope.get::<Scoped>()?;
            Ok(Singleton(1))
        })
        .unwrap()
        .scoped::<Scoped>(|_| Ok(Scoped(1)))
        .unwrap()
        .build();
    assert!(dependencies.scope().get::<Singleton>().is_err());
    let cyclic = Dependencies::builder()
        .singleton::<Singleton>(|scope| {
            scope.get::<Singleton>()?;
            Ok(Singleton(1))
        })
        .unwrap()
        .build();
    assert!(cyclic.scope().get::<Singleton>().is_err());
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let failing = Dependencies::builder()
        .scoped::<Scoped>(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Err(DependencyError("secret".into()))
        })
        .unwrap()
        .build();
    let scope = failing.scope();
    assert!(scope.get::<Scoped>().is_err());
    assert!(scope.get::<Scoped>().is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let app = Nancy::new("/")
        .dependencies(failing)
        .get("/", |ctx: &Context| {
            ctx.resolve::<Scoped>()
                .map(|_| -> &'static str { panic!("business side effect") })
        });
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
    assert!(Dependencies::default().scope().get::<u32>().is_err());
}
struct External;
struct Adapter;
impl DependencyResolver for Adapter {
    fn resolve(
        &self,
        id: TypeId,
        _: &DependencyScope,
    ) -> Result<Option<DependencyValue>, DependencyError> {
        Ok((id == TypeId::of::<External>()).then(|| Arc::new(External) as DependencyValue))
    }
}
#[test]
fn external_resolver_adapters_work_without_a_container_dependency() {
    let dependencies = Dependencies::builder()
        .resolver(Adapter)
        .value(Arc::new(4u32))
        .unwrap()
        .build();
    let scope = dependencies.scope();
    assert!(scope.get::<External>().is_ok());
    assert_eq!(*scope.get::<u32>().unwrap(), 4);
    assert!(scope.get::<String>().is_err());
}
#[tokio::test]
async fn request_start_and_handler_share_the_same_scope() {
    let dependencies = Dependencies::builder()
        .scoped::<Scoped>(|_| Ok(Scoped(42)))
        .unwrap()
        .build();
    let app = Nancy::new("/")
        .dependencies(dependencies)
        .get("/", |ctx: &Context| {
            let state = ctx.resolve::<Scoped>().unwrap();
            let previous = ctx.extension::<Arc<Scoped>>().unwrap();
            assert!(Arc::ptr_eq(&state, &previous));
            "ok"
        })
        .bootstrap()
        .request_start(|info| {
            let state = info
                .resolve::<Scoped>()
                .map_err(|e| nancyrx::LifecycleError(e.0))?;
            info.insert(state);
            Ok(())
        })
        .build()
        .unwrap();
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
}
