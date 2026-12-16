# From NancyFX 2.x concepts to NancyRx

This guide is for moving a C# NancyFX 2.x application to Rust. It is a concept and
extension-point mapping, not a source converter. Review the [parity inventory](https://github.com/kunjee17/NancyRx/blob/main/docs/parity.md)
and [release scope](https://github.com/kunjee17/NancyRx/blob/main/docs/release.md)
for deliberate adaptations and remaining optional adapters.

A Nancy `NancyModule` becomes a composable `Nancy` value. Builder syntax is
always available; the optional `macros` feature adds the `nancy!` DSL. Both
register the same routes and handlers. Explicit values replace assembly scanning
and bootstrapper reflection:

```rust
use nancyrx::{Context, Nancy};
let users = Nancy::new("/users")
    .get("/{name}", |ctx: &Context| format!("Hello, {}!", ctx.params["name"]));
let app = Nancy::new("/").get("/", || "Hello, world!").include(users);
```

Owned module values compose at startup. Async callbacks that outlive registration
own captured dependencies, commonly an `Arc`; request state belongs in typed
extensions and `Context`. Do not introduce mutable process globals to imitate a
CLR container. Read `docs/dependencies.md` and `docs/lifecycle.md` for per-request
scopes and startup/shutdown hooks.

Nancy's dynamic parameters become strings in `ctx.params` or explicit typed
binding. DTOs implement Serde deserialization; validators are registered by type.
Binding source/merge/update policies are explicit: select `bind_json`, `bind_form`
or body-only binding when an API must not accept route/query overrides. See
`docs/binding.md` and `docs/validation.md` for exclusions, errors and policies.
Negotiated models are explicit values rather than dynamic CLR objects:

```rust
use nancyrx::{Context, Nancy, negotiate};
use serde_json::json;
let app = Nancy::new("/api").get("/hello/{name}", |ctx: &Context| {
    negotiate(json!({"hello": ctx.params["name"]}))
});
```

MiniJinja is the runtime view engine; Askama templates live in an application-owned
integration. Existing SSVE capability mappings use native template syntax, not
original SSVE grammar. Razor, Markdown, Liquid, Mustache and Spark role adapters
remain deferred; Tera is a separate follow-up. Read `docs/views.md` and the
compiled-view fixture for escaping, discovery, layouts and custom engines.

`examples/nancyfx_guide.rs` runs a combined Forms UI and bearer API. Its factory
in `examples/support/nancyfx_guide.rs` injects user/token verification callbacks,
uses encrypted cookies and CSRF, renders native views, and validates API models.
The UI checks the Forms identity scheme; its cookie cannot authorize the bearer
API. A real account store should recheck account status in the Forms lookup.
Set a base64url (unpadded) 64-byte `NANCY_SECURITY_KEY`, a 12+ byte
`NANCY_EXAMPLE_PASSWORD`, and a 32+ byte `NANCY_BEARER_TOKEN`. The example account
is `alice`. It requires HTTPS by default; set `NANCY_ALLOW_HTTP=1` only for local
HTTP development. Run `cargo run --example nancyfx_guide`. The native host listens
on loopback port 3000 and drains on Ctrl-C. See `docs/security.md`,
`docs/localization.md` and `docs/hosting.md` for authentication/CSRF, culture
resolution and deployment behind a trusted TLS proxy.

Custom extensions use public Rust traits/registries: route resolvers in
`docs/routing-configuration.md`, binders in `docs/binding.md`, serializers in
`docs/negotiation.md`, view engines in `docs/views.md`, validators in
`docs/validation.md`, diagnostic providers in `docs/diagnostics.md`, and Tower or
native host integration in `docs/hosting.md`. Explicit registration makes the
available behavior visible at startup. CLR assemblies/plugins require a Rust
implementation of the corresponding contract; there is no CLR ABI bridge.

`tests/fixtures/release-consumer/extension` is an independent external crate that
registers a validator and module using public APIs. `just release-check` builds
that consumer against the actual `.crate` archive, tests API and Forms/session
flows, then runs native HTTP after removing package and consumer source trees.
Rust examples in this guide are included in doctests for both core and full
feature configurations. See `docs/testing.md` for in-memory Browser flows and
`docs/robustness.md` for corpus, properties and fuzzing.
