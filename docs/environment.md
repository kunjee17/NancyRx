# Typed configuration environment

`Environment::builder()` supplies typed defaults for routing, JSON, XML, views,
tracing and diagnostics. `set(value)` overrides a default once; a second explicit
override is an error. Use `replace(value)` for intentional replacement of an existing
type. `provide_default(|| value)` skips its factory when a user override exists;
duplicate default providers are errors. `EnvironmentBuilder::empty()` supports
custom provider sets. `get::<T>` returns `None` for missing types; `require::<T>`
returns a named configuration error. Types implement `ComponentConfiguration`,
including optional validation. `build()` validates selected values.

```rust
use nancyrx::{Environment, Nancy, RouteConfiguration};
let environment = Environment::builder()
    .set(RouteConfiguration::strict()).unwrap()
    .build().unwrap();
let app = Nancy::new("/").environment(environment).unwrap()
    .get("/", || "Hello");
```

Application environments expose no mutable accessor and remain isolated across
clones/independent applications. `ctx.environment()` reads the selected application
environment. Routing helpers synchronize its routing value with the active cache.
Applying an environment without routing configuration fails at startup.

Defaults follow tagged Nancy 2 categories: JSON casing/enum/null flags are false,
XML encoding and runtime view discovery/updates are disabled. Diagnostics are
disabled at `/_Nancy`, with cookie `__ncd` and a 15-minute timeout. Tracing/error
traces default off in all Rust builds, differing from Nancy's debug-dependent trace
display. JSON/XML byte/depth limits are explicit Rust additions. Registering these
categories does not implement later serializer/view/diagnostics features; their
issues consume the settings. Rust bodies use UTF-8; converter extension contracts
replace .NET converter types.
