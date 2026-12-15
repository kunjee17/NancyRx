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
Body binding and native streaming belong to later phases. The synthetic authority
is `localhost`; tests using `secure` need no certificate or TLS connection.

`override_dependency(value)` stores a typed default request extension.
`.extension(value)` on a request overrides the browser default. Applications
must read that extension explicitly; closure-captured dependencies cannot be
replaced by a container. This is Rust's explicit alternative to Nancy bootstrapper
container overrides. Browser clones retain the configured defaults.

`BrowserResponse` exposes exact bytes, headers and status; `text` validates UTF-8.
Assertion helpers panic on mismatch. HTTP error statuses remain successful client
results; invalid inputs, HTTP request construction failures and service errors are
distinct `BrowserError` variants. Cookies are explicit per request in this phase;
there is no redirect following, automatic cookie jar, DOM engine or live network.
