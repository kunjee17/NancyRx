use nancyrx::{
    Browser, Context, DirectoryViews, EmbeddedViews, Environment, Nancy, StatusCode,
    ViewConfiguration, ViewSourceProvider, Views,
};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "view-sources-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, source: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
#[tokio::test]
async fn embedded_and_directory_providers_render_with_nested_paths_and_ignore_other_files() {
    let directory = Scratch::new();
    directory.write("views/Home.html", "Hello {{Model.name}}");
    directory.write("secrets.txt", "private");
    let sources = DirectoryViews::new(&directory.0).sources().unwrap();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].name, "views/Home.html");
    for views in [
        Views::new()
            .provider(DirectoryViews::new(&directory.0))
            .unwrap(),
        Views::new()
            .provider(EmbeddedViews(&[(
                "views/Home.html",
                "Hello {{Model.name}}",
            )]))
            .unwrap(),
    ] {
        Browser::new(Nancy::new("/").views(views).get("/", |ctx: &Context| {
            ctx.view("Home", json!({"name":"Nancy"}))
        }))
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("Hello Nancy");
    }
}
#[tokio::test]
async fn runtime_discovery_and_updates_are_independent_and_do_not_change_frozen_apps() {
    for (discovery, updates) in [(false, false), (true, false), (false, true), (true, true)] {
        let directory = Scratch::new();
        directory.write("Home.html", "old");
        let views = Views::new()
            .provider(DirectoryViews::new(&directory.0))
            .unwrap();
        let environment = Environment::builder()
            .set(ViewConfiguration {
                runtime_discovery: discovery,
                runtime_updates: updates,
            })
            .unwrap()
            .build()
            .unwrap();
        let browser = Browser::new(
            Nancy::new("/")
                .environment(environment)
                .unwrap()
                .views(views)
                .get("/", |ctx: &Context| ctx.view("Home", json!({})))
                .get("/new", |ctx: &Context| ctx.view("New", json!({}))),
        );
        browser.get("/").send().await.unwrap().assert_body("old");
        directory.write("Home.html", "new");
        directory.write("New.html", "discovered");
        browser
            .get("/")
            .send()
            .await
            .unwrap()
            .assert_body(if updates { "new" } else { "old" });
        let found = browser.get("/new").send().await.unwrap();
        if discovery {
            found.assert_body("discovered");
        } else {
            found.assert_status(StatusCode::INTERNAL_SERVER_ERROR);
        }
        std::fs::remove_file(directory.0.join("Home.html")).unwrap();
        browser
            .get("/")
            .send()
            .await
            .unwrap()
            .assert_status(if updates {
                StatusCode::INTERNAL_SERVER_ERROR
            } else {
                StatusCode::OK
            });
    }
}
#[test]
fn providers_reject_invalid_utf8_missing_roots_and_size_or_file_overflow() {
    let directory = Scratch::new();
    directory.write("A.html", "four");
    directory.write("B.html", "more");
    let mut provider = DirectoryViews::new(&directory.0);
    provider.max_files = 1;
    assert!(provider.sources().is_err());
    provider.max_files = 10;
    provider.max_bytes = 7;
    assert!(provider.sources().is_err());
    provider.max_bytes = 8;
    assert_eq!(provider.sources().unwrap().len(), 2);
    std::fs::write(directory.0.join("A.html"), [255]).unwrap();
    assert!(provider.sources().is_err());
    assert!(
        DirectoryViews::new(directory.0.join("missing"))
            .sources()
            .is_err()
    );
}
#[cfg(unix)]
#[test]
fn directory_provider_rejects_symlink_escape() {
    let directory = Scratch::new();
    std::os::unix::fs::symlink("/etc/passwd", directory.0.join("Escape.html")).unwrap();
    assert!(DirectoryViews::new(&directory.0).sources().is_err());
}
