# Status pages and request failures

```rust
use nancyrx::{Nancy, StatusCode};
let app = Nancy::new("/")
    .get("/", || "Hello")
    .status_handler(StatusCode::NOT_FOUND, |_, _| "No such page")
    .status_handler(StatusCode::INTERNAL_SERVER_ERROR, |_, _| "Please try later");
```

Status rendering runs once after application pipelines and error recovery, before
HEAD/bodyless normalization. Callbacks receive context and the original response.
The original status is preserved, and protocol headers such as Allow carry over
unless the callback supplies a replacement. Body framing and content type come
from the replacement. Registration for the same code replaces the previous
callback; configuring clones leaves the original unchanged. Root application
status policy applies to included modules.

`status_handler` renders framework-generated responses and explicit empty
responses. Intentional bodies survive by default. Use `status_handler_with_body`
to opt in to replacing those bodies too. This is a Rust adaptation of Nancy 2's
custom-first status handlers and its default handler's preservation of existing
contents. Existing plain-text routing responses remain the built-in fallback;
there is no dependency on embedded HTML views or debug-only rendering.

`RequestError` carries a stage, status and internal message. Returned handler
Results become Handler failures; pipeline hooks identify Before/After/OnError;
conditions, resolvers, dependencies, transport/model binding, middleware and
renderers have distinct stages. Use `RequestError::response()` to preserve an
explicit stage/status when returning a classified failure from a handler (a
generic Result error intentionally uses its Display message and Handler stage).
Module OnError runs before global OnError. Global error callbacks can inspect
`ctx.extension::<RequestError>()` as well as their error argument. A handled
module error resumes global After; global OnError does not restart After.

Default error responses omit internal messages in debug and release. Opt in with
`TraceConfiguration { display_error_traces: true, ..Default::default() }` in the
application environment to show plain-text failure details when no custom page
handles the generated response. Panic messages remain opaque. Trace output uses
text/plain, so exception messages are not interpreted as HTML. Applications own
the contents of their explicitly supplied error pages.

A panic or returned error in a status callback produces an empty 500. It does
not reenter OnError or another status callback, even a registered 500 renderer.
This bounded fallback also works in release builds. Malformed query translation
still rejects before pipelines/status callbacks; typed binding failures after
translation use the classified Binding contract.
