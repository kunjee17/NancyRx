# Trying the nancy! DSL

`nancy!` is a declarative Rust macro that expands to the existing `Nancy` methods.
It adds an authoring style while keeping the same routes, hooks, responses and
Tower service. The reusable type remains `Nancy`; the DSL has its own name.

The builder is always available. The DSL is disabled by default; enable the
`macros` feature to export `nancy!`. A downstream app using a sibling checkout
can opt in with:

```toml
[dependencies]
nancyrx = { path = "../nancyrx", features = ["macros"] }
```

The current `macro_rules!` implementation lives behind that feature in the same
crate. There is no separate macro package to install for this prototype.

## Hello world

```rust
use nancyrx::nancy;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    nancy! {
        "/" {
            get "/" => "Hello, world!\n";
        }
    }
    .run("127.0.0.1:3000")
    .await
}
```

Run `cargo run --locked --features macros --example macro_hello`.

## Parameters, state and a before hook

Both versions take the same ordinary Rust dependency:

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

The macro version, using the same `Arc` and atomic imports, is:

```rust
use nancyrx::{Nancy, StatusCode, nancy};

fn greetings(visits: Arc<AtomicUsize>) -> Nancy {
    nancy! {
        "/greetings" {
            before => |ctx| {
                (ctx.header("x-demo-key") != Some("nancy"))
                    .then_some(StatusCode::FORBIDDEN)
            };

            get "/hello/{name}" => |ctx| {
                let visit = visits.fetch_add(1, Ordering::Relaxed) + 1;
                format!("Hello, {}! Visit {visit}.\n", ctx.params["name"])
            };
        }
    }
}
```

Run `cargo run --locked --features macros --example macro_greetings`. It exposes the same guarded
greeting route and public `/stats/` route as the method-based example:

```sh
curl -i http://127.0.0.1:3000/greetings/hello/Nancy
curl -H 'x-demo-key: nancy' http://127.0.0.1:3000/greetings/hello/Nancy
curl http://127.0.0.1:3000/stats/
```

## Composition and mixing styles

```rust
let app = nancy! {
    "/" {
        get "/" => "Home";
        include greetings(visits);
        include Nancy::new("/health").get("/ready", || "Ready");
    }
}.get("/extra", || "Extra");
```

An `include` expression runs once during construction. Its module keeps its own
prefix and hooks. Included modules can themselves come from either syntax.

## Current grammar and tradeoffs

| Declaration | Meaning |
|---|---|
| `get "/path" => expression;` | Evaluate the expression for each matching GET |
| `get "/path/{name}" => \|ctx\| expression;` | Give the handler a typed request context |
| `before => \|ctx\| expression;` | An optional response: `None` continues, `Some` stops |
| `include expression;` | Include an independently built module |

Prefixes and route paths are string literals. Declarations require semicolons.
Bodies are ordinary Rust expressions, including blocks, function calls and
formatting. The macro does not interpret strings or evaluate route bodies during
registration. The `|ctx|` binding can have any identifier name.

Generated handlers and hooks use `move` closures so their state can outlive the
factory function. Clone shared ownership explicitly before using the same value
in multiple handlers. A body that returns an owned captured value may need to
clone it, just as it would with the method API. The macro does not change Rust's
borrowing, `Fn`, `Send` or `Sync` rules.

This version removes `&Context` annotations and route closure scaffolding. It
adds braces, arrows and a small grammar, and template bodies may need manual
formatting. It does not check parameter names against path literals at compile
time. Async handlers and additional verbs remain future work for both APIs.
Use the methods for computed prefixes or route paths.

`tests/macros.rs` compares actual method/macro example responses and state changes,
and checks lazy evaluation, registration order, module scope, mixed composition
and generated type hygiene. Documentation tests cover supported forms and reject
unsupported verbs, missing separators and computed prefixes.
The core configuration also tests that `nancy!` cannot be imported while its
feature is disabled. Macro examples and their integration test target declare
`required-features = ["macros"]`, so Cargo skips them in a builder-only build.
