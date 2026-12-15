# Parameter, state and before-hook example

Both versions implement the same small contract:

- `GET /greetings/hello/{name}` requires `x-demo-key: nancy`.
- Rejected requests return 403 without incrementing the shared counter.
- Successful requests return `Hello, {name}! Visit {n}.` as plain text.
- `GET /stats/` reads that same counter without requiring the greeting header.

This exercises module composition and a demo request guard. It is a prototype of
request handling, not the complete Nancy 2.x authentication subsystem.

## NancyRX

The reusable module in `examples/support/greetings.rs` is:

```rust
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use nancyrx::{Context, Nancy, StatusCode};

pub fn greetings(visits: Arc<AtomicUsize>) -> Nancy {
    Nancy::new("/greetings")
        .before(|ctx| {
            (ctx.header("x-demo-key") != Some("nancy"))
                .then_some(StatusCode::FORBIDDEN)
        })
        .get("/hello/{name}", move |ctx: &Context| {
            let visit = visits.fetch_add(1, Ordering::Relaxed) + 1;
            format!("Hello, {}! Visit {visit}.\n", ctx.params["name"])
        })
}
```

The application includes this module alongside an independent stats module.
`tests/greetings.rs` imports the actual example factory and tests its behavior.

## Axum

One idiomatic equivalent uses explicit path/state extractors and route middleware:

```rust
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use axum::{
    Router,
    extract::{Path, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    routing::get,
};

type Visits = Arc<AtomicUsize>;

async fn demo_guard(request: Request, next: Next) -> Result<Response, StatusCode> {
    let key = request.headers().get("x-demo-key")
        .and_then(|value| value.to_str().ok());
    if key != Some("nancy") {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(next.run(request).await)
}

async fn hello(Path(name): Path<String>, State(visits): State<Visits>) -> String {
    let visit = visits.fetch_add(1, Ordering::Relaxed) + 1;
    format!("Hello, {name}! Visit {visit}.\n")
}

fn greetings(visits: Visits) -> Router {
    Router::new()
        .route("/hello/{name}", get(hello))
        .route_layer(middleware::from_fn(demo_guard))
        .with_state(visits)
}
```

Compose it with `.nest("/greetings", greetings(visits))`. The guard is applied to
the greeting router, while the stats route is registered separately. A standalone
Axum 0.8 comparison fixture was compiled and tested locally for the contract above.

References: [Axum middleware](https://docs.rs/axum/latest/axum/middleware/fn.from_fn.html),
[path extraction](https://docs.rs/axum/latest/axum/extract/struct.Path.html),
[shared state](https://docs.rs/axum/latest/axum/extract/struct.State.html).

## What the comparison tells us

| Concern | NancyRX prototype | Axum example |
|---|---|---|
| Module boundary | Prefix and before hooks belong to the module | Router is mounted at a prefix and gets route middleware |
| Route values | Request context with named string captures | Typed path extractor |
| Shared state | Ordinary Rust dependency captured in a closure | Explicit state extractor in this version |
| Before behavior | Return an optional response | Middleware decides whether to call `Next` |
| Handler execution | Synchronous for now | Async |

Axum also supports captured state and inline closures, so extractors and separate
named functions are choices in this example, not compulsory ceremony. Its typed
extractors and async middleware cover substantially more behavior than this
NancyRX slice. The useful distinction to explore is a cohesive module API with
direct hooks and plain results. Line count alone does not establish an advantage.

The current Rust tradeoffs are explicit: context-taking closures require a type
annotation when sharing the `get` method with zero-argument closures; parameters
are strings rather than typed values; shared ownership still needs `Arc` when a
dependency outlives registration. The opt-in [`nancy!` front end](macro-syntax.md)
removes the context annotation and uses these same module/handler contracts.

No performance comparison is claimed here. NancyRX now uses `matchit` for route
selection and `percent-encoding` for captured values. Those are shared building
blocks, with NancyRX's module and hook behavior implemented above them.
