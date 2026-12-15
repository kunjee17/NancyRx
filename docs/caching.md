# Caching and JSONP

```rust
use nancyrx::{Nancy, Context, CachePolicy, text};
let policy = CachePolicy::new().etag("\"version-1\"").unwrap()
    .cache_control("public, max-age=60").unwrap();
let app = Nancy::new("/").get("/", move |ctx: &Context| {
    policy.apply(ctx, text("content"))
});
```

CachePolicy applies checked ETag, Last-Modified and Cache-Control metadata. On a
200 GET/HEAD response, matching If-None-Match or If-Modified-Since produces 304
without polling the original body. If-None-Match takes precedence, weak comparison
and tag lists/wildcards are supported, and dates compare at whole-second precision.
Malformed dates do not suppress the response. POST and non-200 responses retain
their bodies. These HTTP adaptations extend Nancy 2.x CacheHelpers' single-tag
comparison while preserving its conditional-response role. Explicit policy values
override the corresponding response metadata. Cacheability remains an application
decision; authenticated data should use private/no-store as appropriate.

JSONP is disabled by default. Nancy.jsonp(true) enables it for successful GET JSON
formatters/negotiation results, marked by the framework as eligible. Arbitrary
explicit responses do not become JSONP simply by declaring application/json.
The default query parameter is callback; JsonpConfiguration can change it and its
bounded materialization limit through Environment configuration. POST, HEAD,
non-JSON, error and conditional 304 responses are left unchanged.

Only ASCII JavaScript identifier paths up to 128 bytes are accepted; duplicate
parameters, expressions, brackets and prototype-related segments produce 400.
The integration writes callback(JSON);, sets application/javascript UTF-8 and
nosniff, and removes representation validators while setting no-store and the
correct length. This deliberately hardens Nancy's retained JSONP capability.
It does not enable cross-origin access to arbitrary explicit response bodies.

References: pinned Nancy v2.0.0 CacheHelpers and Jsonp; [HTTP date utilities](https://docs.rs/httpdate/latest/httpdate/).
