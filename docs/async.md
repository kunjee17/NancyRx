# Async handlers, hooks and cancellation

```rust
use nancyrx::{Context, Nancy, Pipeline, StatusCode};
let hooks = Pipeline::new()
    .before_async("authorize", |ctx| async move {
        (ctx.header("x-key") != Some("nancy")).then_some(StatusCode::FORBIDDEN)
    }).unwrap()
    .after_async("header", |_, mut response| async move {
        response.headers_mut().insert("x-app", "nancy".parse().unwrap());
        response
    }).unwrap();
let app = Nancy::new("/")
    .get_async("/hello/{name}", |ctx: Context<'static>| async move {
        format!("Hello, {}!", ctx.params["name"])
    })
    .module_pipeline(hooks);
```

All seven verbs have `_async` variants, plus `route_async` for arbitrary methods
and `route_when_async` for synchronous selection conditions with an async handler.
Async handlers take owned Context or no arguments. Context clones share their
request-local state. Returned values use the same IntoResponse contract as sync
handlers. Builders, route metadata, optional captures and inclusion are shared.
Sync handlers retain `|ctx: &Context|`; they still must avoid blocking the executor.

Pipelines accept `before_async`, `after_async` and `on_error_async`, with the same
named ordering and checked `_async_at(index, name, hook)`, `replace_*_async` and
`remove` operations. Before/OnError return optional responses or fallible optional
responses. Async After owns and returns the response (or a Result response),
avoiding a borrow across await. Sync and async hooks can alternate. Panic/error
classification, short circuits and nonrecursive recovery follow the sync contract.
Bootstrap initialization, dependency factories, lifecycle start/end, predicates
and status renderers remain synchronous; perform asynchronous work in pipelines.

With the optional macros feature, routes can use:
`get "/hello/{name}" => async |ctx| { format!("Hello, {}!", ctx.params["name"]) };`
or `get "/" => async { "Hello" };`. The DSL is syntax over the same route API.

`Nancy::request_timeout(Duration)` bounds body collection, global/module hooks,
module middleware readiness, handler execution and error recovery. Alternatively,
insert `RequestControl::new(CancellationToken)` into HTTP request extensions and
optionally call `with_deadline(tokio::time::Instant)`. The earlier deadline wins.
Each request derives its own child token; completing/dropping a request cancels
that child and its children, never the parent or sibling requests.

`ctx.request_control()` exposes the token/deadline. Forward it to downstream work
or use `ctx.call_service(service, request).await`, which waits for Tower readiness
on the same service instance, forwards control in extensions, and bounds the
downstream future. Service errors become Middleware failures. `control.run(future)`
can similarly bound other async work. Background tasks must observe the token;
the framework cannot cancel detached tasks that ignore it.

Explicit cancellation returns 408; elapsed deadlines return 504. Both drop the
pending request future and its scoped values, then allow the synchronous status
renderer to customize the response. They do not restart async error hooks that
could themselves still be pending. The timeout context has original request
metadata, no selected route, and a classified RequestError extension. Dropping a
request without awaiting a response still signals cancellation and runs lifecycle
teardown. Escaped user-owned Context/Arc clones retain their resources until the
user drops them. Rust cannot preempt blocking synchronous callbacks.

Nancy is always ready. Outer Tower layers own application admission/overload
policy; the native host honors their readiness/errors. Module layers are polled
after selection and may pend, reject or fail; the request deadline bounds that
wait. Dropping a pending future releases its readiness reservation according to
that layer's own cancellation contract. No internal worker queue or busy polling
is introduced. HTTP/1 graceful draining remains a separate feature.
