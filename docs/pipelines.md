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


## Module hooks and Tower layers

`module_pipeline(Pipeline)` applies named Before/After/OnError hooks to the
modules own routes, including routes declared earlier. Included modules keep
independent hooks and layers. Application policy comes from the root Nancy.

Order: outer application Tower → application Before → route selection/condition
→ module Tower readiness/request → module state factories → legacy before hooks
→ module Before → handler → module After → module Tower response → application
After → outer Tower response. Dependencies resolve lazily when requested;
request-scoped services are available in every callback. A module Before response
still runs module After. Unhandled module errors reach global OnError; a module
OnError response resumes global After. Error hooks run once outside the module
Tower stack, so they can also handle readiness/call errors. Failed After hooks do
not restart After. Errors in module OnError fall back to global OnError.

`module_layer(layer)` wraps a `ModuleEndpoint`, a Tower service accepting
`http::Request<hyper::body::Bytes>`. Readiness and call use the same cloned service
instance. Multiple registrations nest, with the last layer outermost. Layers may
inspect/replace the payload, headers, URI and extensions; route selection has
already happened, so URI changes do not reroute. The handler sees the transformed
request snapshot. Root applications remain ordinary Tower services and can use
`layer.layer(app)` as before. Cloning/configuring one module leaves others intact.

Nancy now awaits bounded request collection before application pipelines. `()`
(empty), Bytes, Vec<u8>, String, Full<Bytes> and native Incoming are supported;
wrap other streaming bodies in `HttpBody(body)`. TransportConfiguration defaults
to 8 MiB, counts actual bytes across frames and yields 413 on overflow, 400 on
transport failure, through global OnError. Context.body() exposes immutable,
reference-counted bytes for module interoperability. This is bounded buffering,
not a streaming handler API; model binding has separate component limits.
Dropping a pending response future drops collection/middleware and scoped state.
