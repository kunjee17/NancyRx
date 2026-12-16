# NancyRx

A NancyFX 2.x-inspired web framework for Rust with composable modules, direct
verb/path registration, plain return values, and optional macro syntax.
It uses Tower, Hyper, and Tokio directly.

The [Nancy 2.x parity baseline](docs/parity.md) pins the reference release and
maps feature contracts to their issues, source and executable test targets.

The complete hello-world application in `src/main.rs` is:

```rust
use nancyrx::Nancy;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    Nancy::new("/")
        .get("/", || "Hello, world!\n")
        .run("127.0.0.1:3000")
        .await
}
```

The builder is available by default. The experimental `nancy!` DSL is opt-in
through the `macros` feature and builds the same `Nancy`:

```rust
use nancyrx::nancy;

let app = nancy! {
    "/" {
        get "/" => "Hello, world!\n";
    }
};
```

Run `cargo run --locked --features macros --example macro_hello` for a complete macro-style server,
or `cargo run --locked --features macros --example macro_greetings` for the parameter/state/hook
example. See [macro syntax](docs/macro-syntax.md) for the two forms side by side.

A downstream application using this checkout can enable the DSL in `Cargo.toml`:

```toml
[dependencies]
nancyrx = { path = "../nancyrx", features = ["macros"] }
```

## Compose modules

Define modules as ordinary functions, including functions exported by another
crate, then include them in an application:

```rust
use nancyrx::Nancy;

fn greetings() -> Nancy {
    Nancy::new("/greetings")
        .get("/hello", || "Hello!\n")
        .get("/goodbye", || "Goodbye!\n")
}

fn application() -> Nancy {
    Nancy::new("/")
        .get("/", || "Hello, world!\n")
        .include(greetings())
}
```

`include` preserves each module's own application-relative prefix. The routes
above are `/`, `/greetings/hello`, and `/greetings/goodbye`.
Run the complete composition example with `cargo run --locked --example composition`.

Handlers can capture shared application state and return a static string, an
owned `String`, or an explicit `nancyrx::Response`. A module is itself a Tower
service, so middleware can wrap it using `tower::ServiceBuilder`. Pass that service
and a bound Tokio listener to `nancyrx::serve` when hosting a middleware stack.

## Prototype boundaries

This is an API experiment for Nancy 2.x behavior, including features inherited
from 1.x. It supports synchronous and async handlers, standard HTTP verbs, named/optional/greedy
and regex captures, typed constraints, conditional routes and module-level before
hooks. Body binding includes forms, JSON, XML and multipart data; graceful shutdown
and further host adapters are planned in milestone 9.
Ambiguous unconditional routes and malformed declarations fail during construction.
Nancy 2 defaults use case-insensitive literals and ignore empty path segments;
`RouteConfiguration::strict()` preserves case and slash significance. A module
prefix `/api/` is normalized to `/api`; its route `/` matches `/api` and `/api/`
under the default policy. See [routing configuration](docs/routing-configuration.md).

Ordinary Rust methods and the optional `nancy!` DSL build the same modules.
The macro supplies context annotations and wraps response bodies in `move`
closures; Rust ownership and registration-time validation still apply. The DSL
is disabled by default. Native server applications are the current target;
WASM is deferred.

Route registration happens at construction time, and service clones share the
route table. Static string bodies use shared bytes. The prototype uses startup-compiled route matchers and dynamically dispatched handler/hook calls; captured values are decoded
into request-local strings. This is not a zero-overhead
claim. Startup latency, throughput, tail latency and memory use need release-mode
measurements as the framework grows. Fast startup and performance are design
goals, not guarantees supplied by the language.

## Parameters, state and a before hook

The next example keeps a shared visit counter, captures a name from the URL, and
checks a demo header before invoking the greeting handler:

```rust
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use nancyrx::{Context, Nancy, StatusCode};

fn greetings(visits: Arc<AtomicUsize>) -> Nancy {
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

Run `cargo run --locked --example greetings`, then try:

```sh
curl -i http://127.0.0.1:3000/greetings/hello/Nancy
curl -H 'x-demo-key: nancy' http://127.0.0.1:3000/greetings/hello/Nancy
curl http://127.0.0.1:3000/stats/
```

The first request returns 403 and leaves the counter unchanged. The second
returns `Hello, Nancy! Visit 1.`; the public stats module returns `Visits: 1`.
Shared state is an ordinary function dependency captured by the handler.

Before hooks return `None` to continue or `Some(response)` to stop. They run in
registration order after route/method matching and parameter decoding. Hooks
apply to all routes declared directly on that module, regardless of whether
`before` appears before or after `get`. Included modules retain their own hooks;
a parent's module hook does not become an application-wide hook. Callbacks can read request metadata and use typed request-local extensions. Synchronous callbacks must not block the executor.

Raw URI segments decode as UTF-8 exactly once before matching; their boundaries stay fixed.
Invalid escapes/UTF-8 in captures return 400 before any hook executes. Encoded
slashes stay capture data and do not change which route matched. Literal routes
take precedence over named captures. Context-taking handlers use the explicit
`|ctx: &Context|` annotation; existing zero-argument handlers keep their syntax.

See [the Axum comparison](docs/greetings-comparison.md) for the equivalent example
and the API tradeoffs.

## Run

Install stable Rust, then start the server:

```sh
cargo run --locked
```

In another terminal:

```sh
curl -i http://127.0.0.1:3000/
```

`GET /` returns `200 OK` with `Hello, world!` as plain text. Unknown paths return
`404 Not Found`; other methods on `/` return `405 Method Not Allowed`.
Stop the server with Ctrl+C.

## Check

Use the `justfile` for the same commands locally and in CI:

```sh
just                 # list commands
just build           # build all targets
just test            # nextest, one test worker
just test-one custom_binding
just docs            # doctests, after nextest
just check           # format, parity, build, lint, nextest, doctests in order
just verify          # both feature configurations, then coverage-backed CRAP
```

Local commands run sequentially with one compiler worker and one test worker.
CI uses two workers on each isolated runner. Set NANCY_CHECK_JOBS to override
the worker count; build, lint, test and doctest steps still run in order. Pass
`--no-default-features` as a recipe argument for core-only checks, for example
`just check --no-default-features`. Nextest runs unit/integration tests; doctests
remain a separate `cargo test --doc` step. `just fmt-check` uses `--all`, including
path dependency fixtures.

Install the same pinned tools used by CI, one command at a time:

```sh
export CARGO_BUILD_JOBS=1
cargo install just --version 1.49.0 --locked
cargo install cargo-nextest --version 0.9.133 --locked
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --version 0.8.7 --locked
cargo install cargo-crap --version 0.2.2 --locked
```

GitHub Actions checks core and macro-enabled configurations on every push and
pull request, using these recipes. Commit Cargo.lock to keep dependency resolution
consistent. `just crap` generates coverage using nextest and rejects production
functions with a CRAP score above 30; its scope and threshold are unchanged.
It prints a compact summary. After coverage, `just crap-report` saves the complete
report to target/crap-report.md without flooding the terminal.

The CRAP check analyzes production code, including the server entry point, using
measured line coverage. Test files are excluded; functions without coverage are
scored pessimistically.
The coverage command includes the example factories exercised by integration
tests; the pinned coverage tool otherwise excludes the entire `examples` directory.

`src/lib.rs` defines modules and response conversion; `src/server.rs` adapts Tower
services to Hyper. Tests cover route behavior, module composition, captured state,
middleware, registration errors and a real HTTP connection on an ephemeral port.

## Request context

`Context` preserves the original URI, method and headers alongside the selected
route template and decoded captures/query values. `ctx.params["name"]` remains
available; `get`, `value`, `parse::<T>` and `parse_all::<T>` provide explicit
missing/null/conversion and repeated-value handling. Indexing a missing or null
value panics; scalar typed conversion rejects repeated values. Empty strings stay
empty. Query parsing uses form semantics (`+` is a space), validates UTF-8 and
percent escapes, and decodes once. Malformed matched-request values return 400.

`ctx.insert(value)`, `extension::<T>()` and `remove::<T>()` store typed, cloned
request-local values. Local values override upstream HTTP extensions; removing a
local value reveals the upstream value again. Each request owns its local store.
This replaces Nancy dynamic casts with Rust `FromStr` and typed extension access.
`ctx.set_response(value)` lets a before hook stop dispatch even when returning
`None`; in a handler it replaces the returned response. A hook returning `Some`
takes precedence over its stored response. This state never crosses requests.

Status handlers and safe failure rendering are documented in [errors](docs/errors.md).

Async routes, hooks and cancellation are documented in [async](docs/async.md).

Typed route, query and form binding is documented in [binding](docs/binding.md).

JSON request body binding is documented in [JSON binding](docs/json-binding.md).

XML body mapping and safety limits are documented in [XML binding](docs/xml-binding.md).

Multipart forms and owned file bodies are documented in [multipart](docs/multipart.md).

Existing-model updates and exclusions are documented in [binding policy](docs/binding-policy.md).

Custom model/media binders, aliases and converters are documented in [custom binding](docs/custom-binding.md).

See [validation contracts and guarded handlers](docs/validation.md).

See [declarative and fluent validation rules](docs/validation-rules.md).

See [response negotiation](docs/negotiation.md), [streaming](docs/streaming.md), and [caching/JSONP](docs/caching.md).

### Views

Runtime templates use MiniJinja through `Views::new()` and `ctx.view(...)` or
`ctx.view_model(...)`. Askama can supply typed, compiled templates through
`Views::precompiled_typed`. See [views and migration](docs/views.md) and run
`just view-fixtures` to verify deployment without template sources.
Other template engines, including Tera, are tracked as optional integrations.

See [resource roots and public assets](docs/resources.md) and
[request culture and localization](docs/localization.md) for static mappings,
embedded resources, locale selection and translated texts.

Run `cargo run --example localized_assets` for a source-free asset bundle and
localized MiniJinja page. Visit `/`, `/fr/` and `/assets/app.css`.

See [identity, authentication and security](docs/security.md) for claims policies,
Basic/stateless/Forms authentication, protected cookie sessions, CSRF and HTTPS
requirements. `cargo run --locked --example security` composes a public greeting,
an authenticated API, a CSRF view and cookie sessions. Supply a persisted
64-random-byte key as unpadded URL-safe Base64 in `NANCY_SECURITY_KEY`; its bearer
value `example` is deliberately a demonstration verifier. Use verified TLS in
deployment; the current HTTP runner is for local exploration.

Hosting, TLS, reverse proxies, protocol upgrades and container deployment: [deployment guide](docs/hosting.md).


## Supported core candidate

Milestones 1–10 cover routing, binding/validation, negotiation, native views,
authentication/CSRF/sessions, localization, hosting, diagnostics and testing.
The [release scope](docs/release.md) explicitly lists deferred optional template
adapters and SSVE grammar compatibility. This is not a claim of full Nancy
package compatibility. Publication remains disabled while development is held.

Start with the [NancyFX 2.x concept guide](docs/nancyfx-guide.md). The builder
has no default features; opt into `macros`, `testing`, `diagnostics`, `tracing`,
`tls` and `websockets` independently. See [tracing](docs/tracing.md),
[diagnostics](docs/diagnostics.md), [Browser flows](docs/testing.md) and
[robustness checks](docs/robustness.md).

Use `just verify` for serial local build/lint/nextest/doctest, package consumers
and CRAP30 checks. `just fuzz-smoke` and `just docker-smoke` exercise native
sanitizer fuzzing and the TLS reverse-proxy container deployment separately.
The minimum supported Rust version is 1.98. Licensed under [MIT](LICENSE), with
upstream attribution in [NOTICE](NOTICE).
