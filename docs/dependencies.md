# Explicit dependency lifetimes

```rust
use nancyrx::{Context, Dependencies, Nancy};
struct Counter(u32);
let dependencies = Dependencies::builder()
    .singleton::<Counter>(|_| Ok(Counter(42))).unwrap()
    .build();
let app = Nancy::new("/").dependencies(dependencies)
    .get("/", |ctx: &Context| ctx.resolve::<Counter>().unwrap().0.to_string());
```

`singleton` creates one value per registry, `scoped` caches one value per request,
and `transient` creates a value for each resolution. Factories return checked
`DependencyError` results and receive a `DependencyScope` for constructor dependencies.
Values need Send + Sync, not Clone; resolution returns `Arc<T>`. Explicit registries
can be shared across application clones or isolated by building separate registries.
`value(Arc<T>)` registers an existing singleton; `replace_value` requires an existing
registration. Duplicate types and missing dependencies produce named errors.

Browser/request `Arc<T>` extensions override resolution for that request without
changing the singleton cache. Request-start hooks and selected handlers share a
scope; `RequestInfo::resolve` and `Context::resolve` use the same cache. Legacy
module `state` factories and explicit module/catalog registration remain supported.
`Dependencies::scope()` allows explicit scopes in startup code or adapter tests.

Successful cached values drop in reverse construction order when their scope ends.
An Arc retained by application code deliberately extends that value's lifetime.
Factory errors are cached for singleton/request lifetimes and retried for transients.
Cycles and excessive depth fail instead of recursively waiting; singletons cannot
capture request-scoped registrations or request overrides. First singleton creation
is serialized per registry, while cached values avoid that initialization gate.
Factories are synchronous and must not block or retain their scope indefinitely.

`DependencyResolver` adapts another container using TypeId and checked erased Arc
values. Explicit request overrides and registrations take precedence; adapters are
consulted in registration order for missing types, and incorrect returned types
are errors. External adapters manage their own internal lifetime rules. This is
explicit Rust registration rather than Nancy's assembly/container discovery.
