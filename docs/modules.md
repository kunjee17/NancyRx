# Explicit modules and extension catalogs

`Nancy::new("/prefix")` stays the small module builder. Functions exported by
another crate can return `Nancy` or install entries into a `ModuleCatalog`:

```rust
use nancyrx::{ModuleCatalog, Nancy};
let app = ModuleCatalog::new()
    .register("health", || Nancy::new("/health").get("/", || "ready"))
    .register("users", || Nancy::new("/users").get("/", || "users"))
    .replace("users", || Nancy::new("/users").get("/", || "test users"))
    .build();
assert_eq!(app.routes().len(), 2);
```

Factories run once at registration. Catalog order is insertion order; replacing
an entry retains its position. IDs use ASCII letters, digits, dot, underscore or
hyphen. Duplicate IDs and unknown replacements panic with the ID in the error,
before any listener starts. Normal path and duplicate-route validation also applies.
Shared prefixes are allowed for distinct routes. An empty catalog is valid.
`named("id")` assigns an identity directly; unnamed modules remain supported.
Included modules retain their own prefix, identity, hooks and state factories.

`app.routes()` returns method, full route template, module prefix and optional
identity, sorted by template/method. It invokes no handlers or factories.

`.state(|| MyState::new())` supplies a typed, cloneable value for each matched
request before that module's hooks, regardless of declaration order. Upstream
request extensions override the factory, making Browser dependency overrides
useful. Multiple factories of the same type use the first available value. A state
factory is scoped to directly declared routes, including routes registered later.
Concurrent requests get separate state unless the factory intentionally returns
shared state (for example, the same `Arc`).

Nancy's assembly/type scanning and request-time module constructors become
explicit Rust registration and typed state factories. No runtime reflection or
implicit dependency container is involved. The fixture dependency in
`tests/fixtures/external-module` demonstrates cross-crate extension registration.
