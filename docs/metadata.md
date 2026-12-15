# Route descriptions and metadata modules

Route descriptions expose logical `RouteId`, method, original/normalized templates,
module prefix/identity, optional name/description and typed `RouteMetadata`.
`routes()`, cache `descriptions()`, `route_by_id` and `route_by_name` inspect this
data without running handlers, predicates or request-state factories. Optional
variants share one ID; conditional declarations retain distinct IDs even when
their method/template are identical. IDs persist through clones/configuration
changes, but are process-local rather than durable names.

```rust
use nancyrx::{MetadataModule, Nancy};
#[derive(Clone)]
struct Docs { summary: String }

let app = Nancy::new("/api").named("users")
    .get("/users/{id}", || "user")
    .route_name("users.show")
    .route_description("Show a user")
    .metadata_module(MetadataModule::new("users")
        .describe("users.show", |route| Docs { summary: route.trace_name() }));

let route = app.route_by_name("users", "users.show").unwrap();
assert_eq!(route.metadata.get::<Docs>().unwrap().summary, "GET /api/users/{id}");
```

`route_name`, `route_description` and `route_metadata(value)` apply to the most
recently declared direct route, including all its optional variants. Included
modules keep their own declarations. Names use the same explicit ID characters
as module identities and must be unique within their declaring module.
Different modules can reuse route names. Metadata uses cloned `Send + Sync` Rust
types; `get::<T>` returns `None` and `has::<T>` is false for absent metadata.
Two registrations of the same metadata type on one route are startup errors.

`MetadataModule<T>` replaces Nancy.Metadata.Modules conventions and assembly
scanning with explicit module-identity and route-name registration. Apply it after
declaring/naming routes or composing a catalog. Matching factories run once per
logical route at application construction. Descriptions with unknown module or
route names are ignored; their factories do not run. A later route declaration
requires another explicit metadata-module application. Duplicate descriptions
and conflicts with direct typed metadata fail at startup. Different metadata types
can coexist. Builder and optional macro applications use the same chaining API.

`ctx.route` exposes the selected route's description. `trace_name()` combines its
method with a template normalized under the application slash policy, excluding
the hosting base. It never substitutes request captures, keeping labels bounded.
The original template remains in `pattern`. Cache snapshots keep prior metadata;
changes create a new cache identity and rebuild custom matchers. Treat typed
metadata as immutable; a deliberately shared interior-mutable value still follows
the sharing semantics of its Rust type.
