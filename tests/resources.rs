#[path = "support/resources.rs"]
mod support;
use nancyrx::{
    DirectoryViews, ExecutableRoot, ResourceError, RootPath, RootPathProvider, ViewSourceProvider,
};
use std::io::{Read, Write};
use support::Scratch;
#[test]
fn roots_are_absolute_provider_owned_and_independent_of_working_directory() {
    struct Provider(std::path::PathBuf);
    impl RootPathProvider for Provider {
        fn root_path(&self) -> Result<std::path::PathBuf, ResourceError> {
            Ok(self.0.clone())
        }
    }
    let tree = Scratch::new();
    tree.write("views/é.html", b"Hello");
    tree.write("uploads/seed", b"seed");
    let root = RootPath::from_provider(&Provider(tree.0.clone())).unwrap();
    let provider = DirectoryViews::rooted(&root, "views").unwrap();
    struct WorkingDirectory(std::path::PathBuf);
    impl Drop for WorkingDirectory {
        fn drop(&mut self) {
            std::env::set_current_dir(&self.0).unwrap();
        }
    }
    let previous = WorkingDirectory(std::env::current_dir().unwrap());
    std::env::set_current_dir(std::env::temp_dir()).unwrap();
    let mut text = String::new();
    root.open("views/é.html")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "Hello");
    assert_eq!(provider.sources().unwrap()[0].name, "é.html");
    root.create_new("uploads/new.txt")
        .unwrap()
        .write_all(b"upload")
        .unwrap();
    assert!(root.create_new("uploads/new.txt").is_err());
    drop(previous);
    assert!(ExecutableRoot.root_path().unwrap().is_absolute());
    assert!(RootPath::new("relative").is_err());
    assert!(RootPath::new(tree.0.join("absent")).is_err());
    assert!(RootPath::new(tree.0.join("uploads/seed")).is_err());
}
#[test]
fn root_paths_reject_traversal_separators_encoded_paths_and_invalid_roots() {
    let tree = Scratch::new();
    tree.write("inside/file", b"safe");
    let root = tree.root();
    for name in [
        "",
        "/inside/file",
        "../outside",
        "inside/../file",
        "inside//file",
        "inside\\file",
        "C:/secret",
        "%2e%2e/secret",
        "a\0b",
    ] {
        assert!(root.open(name).is_err(), "{name:?}");
        assert!(root.create_new(name).is_err());
    }
    let narrowed = root.subdirectory("inside").unwrap();
    assert!(narrowed.open("../inside/file").is_err());
    assert!(root.subdirectory("../").is_err());
    assert!(DirectoryViews::rooted(&root, "../views").is_err());
}
#[cfg(unix)]
#[test]
fn roots_reject_final_and_ancestor_symlinks_even_when_targets_are_inside_the_application() {
    let tree = Scratch::new();
    tree.write("Content/ok.txt", b"public");
    tree.write("private.txt", b"private");
    let root = tree.root();
    std::os::unix::fs::symlink("../private.txt", tree.0.join("Content/alias.txt")).unwrap();
    std::os::unix::fs::symlink("Content", tree.0.join("alias")).unwrap();
    assert!(root.open("Content/alias.txt").is_err());
    assert!(root.open("alias/ok.txt").is_err());
    assert!(root.subdirectory("alias").is_err());
    assert!(DirectoryViews::rooted(&root, "alias").is_err());
    assert!(root.create_new("alias/new.txt").is_err());
}
