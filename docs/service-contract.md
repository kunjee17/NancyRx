# Application service contract

`Nancy` implements `tower::Service<Request<B>>` for `B: RequestBody` independently of a network host.
The response is the public `Response` alias, the error is `Infallible`, and the
future is boxed and Send. Dispatch and async handlers run when it is polled. Nancy is always
ready; callers should still use Tower's readiness protocol, for example
`app.oneshot(request).await`, so wrapping middleware can apply backpressure.

Clones are `Send + Sync` and share immutable route tables and handler ownership.
Builder changes use copy-on-write, so adding routes or hooks to one clone does
not change another. Explicitly captured application state may be shared; it must
meet the handler's `Send + Sync + 'static` bounds. Per-request context/captures
are newly created and are not shared between calls.

`serve(listener, stack)` accepts compatible cloned Tower stacks whose errors
convert into `Box<dyn Error + Send + Sync>`. It drives readiness on the same
cloned instance that receives the request. A middleware service error closes
that HTTP connection; it is not silently translated into an HTTP 500. Return an
explicit error response in middleware when the client should receive one. Other
connections remain available. Application and module error pipelines handle failures within Nancy; graceful
shutdown remains separate roadmap work.

`cargo run --example middleware` demonstrates a standard Tower response layer.
`tests/service.rs` exercises pending readiness, clone readiness, readiness failure,
request failure, and a real HTTP host recovering on a new connection. Existing
hello-world, clone-isolation and response-layer tests remain regression coverage.

Reference: [Tower Service contract](https://docs.rs/tower/latest/tower/trait.Service.html)
and [Hyper HTTP/1 service bounds](https://docs.rs/hyper/latest/hyper/server/conn/http1/struct.Builder.html#method.serve_connection).

See [async request control](async.md) for deadlines, cancellation and module readiness.
