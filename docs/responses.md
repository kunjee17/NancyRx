# Responses and URLs

Handlers return text (`&'static str`, `String`), binary (`Bytes`, `Vec<u8>`),
empty `()`, a `StatusCode`, an explicit `Response`, or `Result<R, E>`.
Text is UTF-8 `text/plain`; bytes use `application/octet-stream`. Empty/status
responses have no implicit content type. Explicit responses retain metadata.
A failed `Result` becomes an empty 500 without disclosing the error; applications
can map errors themselves before returning. This is a Rust contract rather than
Nancy's implicit dynamic conversion or exception pipeline.

```rust
use nancyrx::{Nancy, response};
let app = Nancy::new("/").get("/", || {
    response("created")
        .status(201)
        .content_type("text/custom")
        .header("set-cookie", "a=1")
        .header("set-cookie", "b=2")
        .build()
});
```

`build` returns `Result<Response, http::Error>` for invalid status/header data.
`header` appends; `content_type` replaces. The application strips bodies and
transfer encoding for 1xx, 204, 205 and 304, including explicit responses. It
removes content length for 1xx/204, sets it to zero for 205, and retains a supplied
representation length for 304. Streaming and response negotiation are later phases.

`Url::new("/app")?.expand("~/users")` produces `/app/users`, following Nancy's
application-base expansion. `/users`, relative paths and absolute URLs are unchanged.
The base is explicit hosting configuration, separate from a module prefix.
`route("~/users/{name}", &[("name", "a/b")])` substitutes raw values, producing
`/app/users/a%2Fb`. `encode_component` also escapes raw query components. Already
encoded inputs are intentionally escaped again; use raw values with these helpers.

`HttpLinks::new().add("/app/users?page=2", "next", &[("title", "More")])?`
formats a Link header with deterministic parameters, `rel` first, quoted values,
and escaped quotes/backslashes. Targets must already be encoded; control characters,
angle brackets, whitespace and duplicate/reserved parameters are rejected.
Nancy accepted broader dynamic link parameters; Rust exposes validated string pairs.
