# Named application pipelines

```rust
use nancyrx::{Nancy, Pipeline, StatusCode};
let hooks = Pipeline::new()
    .before("authorize", |ctx| {
        (ctx.header("x-key") != Some("nancy")).then_some(StatusCode::FORBIDDEN)
    }).unwrap()
    .after("header", |_, response: &mut nancyrx::Response| {
        response.headers_mut().insert("x-app", "nancy".parse().unwrap());
    }).unwrap()
    .on_error("safe-error", |_, _| Some(StatusCode::INTERNAL_SERVER_ERROR)).unwrap();
let app = Nancy::new("/").get("/", || "Hello").global_pipeline(hooks);
```

Hooks have unique names within each stage. Registration appends; `_at(index, ..)`
inserts, `replace_before/after/on_error` keeps position, and `remove(stage, name)`
removes a checked name. Invalid positions, duplicates and missing names return
`PipelineError`. Pipeline values compose explicitly and clone independently.

Trace: application Before runs before routing, then the selected module's
factories/before/handler, then application After. Before also runs for 404/405.
A Before response skips later Before hooks and all routing/module callbacks, but
still runs After. After can mutate or replace the response. Failures in Before,
handlers/returned Results, conditions, resolvers or After invoke OnError; the
first response wins. After does not restart after an error. Failure inside OnError
falls back to an empty 500 without recursion. This follows the tagged Nancy 2
engine's try/catch ordering. Malformed query translation rejects before pipelines;
path-validation responses pass through the normal status/After path.

Before/error callbacks accept `Option<IntoResponse>` or a fallible Result; After
accepts unit or a fallible Result. Errors become `RequestError` with stage/message
for explicit error handlers; default responses omit internal details. Panics in
user callbacks are caught at the application boundary with an opaque message.
HTTP Result errors now require Display. Explicit status responses are not treated
as thrown errors. Detailed status-handler/development policies belong to #24.

Context owns a request metadata snapshot and shared request-local extensions.
Existing `&Context` annotations and `ctx.route.pattern` remain usable. Before
selection, `resolved_route()` is None and the legacy route field is an empty
description with ID zero. Selected route metadata is available afterward. Predicate
candidates fork the preselection extension map so rejected candidates' insertions
do not leak. Deliberately shared interior-mutable values retain Rust Arc semantics.
Owned metadata prepares async/module interoperability without retaining body borrows.
