# In-memory application tests

`Browser` accepts a cloneable Tower service over `Request<Bytes>` and calls the
complete stack through `oneshot`, including readiness and middleware. No socket
or test-only dispatch path is involved. Integration tests compile as downstream
crates and use only the public API:

```rust
use nancyrx::{Browser, Context, Nancy, StatusCode};

# #[tokio::main]
# async fn main() {
let app = Nancy::new("/").get("/hello/{name}", |ctx: &Context| {
    format!("Hello, {}!", ctx.params["name"])
});
Browser::new(app).get("/hello/Nancy").send().await.unwrap()
    .assert_status(StatusCode::OK)
    .assert_body("Hello, Nancy!");
# }
```

Use `request(Method::POST, "/path")` for arbitrary methods; `get` is shorthand.
`header` appends headers, `query` encodes raw names/values and appends to an
existing query, `cookie` adds validated explicit cookies, `secure` selects HTTPS,
and `body` supplies buffered bytes to the actual service. Middleware can inspect
the bytes; Context.body() exposes bounded bytes; typed binding is a separate API.
The synthetic authority
is `localhost`; tests using `secure` need no certificate or TLS connection.

`override_dependency(value)` stores a typed default request extension.
`.extension(value)` on a request overrides the browser default. Applications
must read that extension explicitly; closure-captured dependencies cannot be
replaced by a container. This is Rust's explicit alternative to Nancy bootstrapper
container overrides. Browser clones retain the configured defaults.

`BrowserResponse` exposes exact bytes, headers and status; `text` validates UTF-8.
Assertion helpers panic on mismatch. HTTP error statuses remain successful client
results; invalid inputs, HTTP request construction failures and service errors are
distinct `BrowserError` variants. The default browser is stateless; cookies are explicit per request. Live network tests use the native Host separately.


With the optional `testing` feature, `.with_cookies()` enables a scoped cookie
jar, `.follow_redirects(8)` follows bounded redirects and `.inspect()` captures
per-request route/module/view/model metadata. Browser clones share their jar;
new independent clients do not. Redirects remain same-origin by default;
`allow_external_redirects()` explicitly permits external origins while
stripping credentials. The jar enforces domain/path/secure/expiry rules and caps
retention at 256 cookies. Responses default to a 4 MiB collection bound with
this feature; `.response_limit(bytes)` customizes it up to 64 MiB.

`response.html()` uses HTML5 parsing and CSS selectors. Assertion helpers include
`assert_selector`, `assert_selector_text`, `assert_view`, `assert_model` and
`assert_module`. Inspection copies bounded JSON model data into that response's
extensions only; it adds no production headers and retains no original model.
Models exceeding 64 KiB are marked truncated. Avoid logging inspected secrets.

`BrowserFixture` composes typed request extensions, default headers and an origin.
Use it for dependency, host, principal and culture fixtures, then apply it with
`.fixture(&fixture)`. Per-request extensions override fixture values. A fixture
is an explicit test input, not an authentication mechanism for production.
