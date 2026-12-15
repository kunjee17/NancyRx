# Resource roots and static assets

`RootPath` opens an absolute application directory once. Relative roots and
missing roots fail at startup. `RootPath::from_provider(&ExecutableRoot)` uses
the executable directory; a host can supply its own `RootPathProvider`.
`RootPath::open`, `create_new` and `subdirectory` use directory capabilities and
reject symlinks in every relative component. They do not depend on later changes
to the process working directory. Resource paths use `/`, support Unicode, and
reject absolute paths, dot/empty segments, control characters, backslashes,
colons and literal percent signs. HTTP paths are decoded once before validation.

For uploaded files, create the destination through `RootPath::create_new` using
a validated relative name. It never overwrites an existing file. These low-level
file methods perform blocking I/O; use them at startup or in a blocking worker.
Static serving already opens and stats files in a Tokio blocking worker, then
streams from that same file descriptor with a byte limit and cancellation.

`DirectoryViews::rooted(&root, "views")` gives the view provider a stable scoped
directory. Embedded views continue to use `EmbeddedViews` and `include_str!`.

```rust
use nancyrx::{Browser, Favicon, Nancy, StaticContent};
use hyper::body::Bytes;
# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let content = StaticContent::empty()
    .favicon(Favicon::Disabled)
    .embedded("/assets", vec![("app.css".into(), Bytes::from_static(b"body{}"))])?;
let app = Nancy::new("/").static_content(content)?;
Browser::new(app).get("/assets/app.css").send().await?.assert_body("body{}");
# Ok(()) }
```

`StaticContent::new(root)` installs the default `/Content` directory mapping.
Add `directory("/assets", "public", ["css", "js"])` or
`file("/metadata", "public/version.json")`. An empty extension list allows all
extensions; an empty string in an allowlist allows extensionless names.
`clear_mappings` removes the default mapping. Mapping the entire application
root is rejected. Duplicate URL mappings fail configuration. Packaged assets use
an immutable map of names and bytes; they require no filesystem copies.

Selection runs for GET/HEAD, before application and module hooks, as Nancy's
static provider does. Static files are public. Serve protected files through
ordinary guarded routes. Missing files and denied extensions continue to normal
routing. Custom named conventions run before built-in mappings, in registration
order. Failures reach the error pipeline with safe default responses.

Files and packaged assets include MIME types from `mime_guess`, exact length,
`nosniff` and cache validators. Conditional requests and HEAD use the shared
response/cache contracts. Cache policy is configurable. File validators use weak
metadata ETags; packaged validators use a non-cryptographic content hash, solely
for HTTP cache validation. File reads never reopen a path after validation.

The favicon has its own early Before behavior: global After still runs.
`Favicon::Auto` tries root `favicon.ico`, then `favicon.png`, then a unique
packaged favicon, then the neutral bundled ICO. Multiple packaged candidates are
an error. `Resource` selects an explicit root-relative file; `Bytes` supplies a
custom image/MIME type; `Disabled` passes through to ordinary routing. Icons are
limited to 64 KiB. Explicit static mappings take precedence over the favicon.

Rust adaptations: automatic icon discovery is bounded to these explicit sources,
rather than recursively scanning an entire application tree. Static/favicon
selection supports GET/HEAD, avoiding Nancy's incidental handling of other verbs.
Root-relative resources are resolved through capabilities and no-follow opens,
rather than relying on path-prefix checks followed by an ordinary file open.

Implementation libraries: [cap-std](https://docs.rs/cap-std/4.0.3/cap_std/),
[cap-fs-ext](https://docs.rs/cap-fs-ext/4.0.3/cap_fs_ext/),
[mime_guess](https://docs.rs/mime_guess/2.0.5/mime_guess/).
