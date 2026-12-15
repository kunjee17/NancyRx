# Routing configuration and extensions

```rust
use nancyrx::{Nancy, RouteConfiguration};
let app = Nancy::new("/api")
    .routing_config(RouteConfiguration {
        application_base: "/mount".into(),
        ..RouteConfiguration::default()
    })
    .get("/hello", || "hello");
```

Nancy 2 defaults apply: literals are case-insensitive, empty path segments are
removed, HEAD maps to GET and method mismatches produce 405. Thus
`/mount/API//hello/` matches this application. `RouteConfiguration::strict()`
keeps case and empty segments significant. Changing configuration revalidates
collisions at construction. Included modules use the receiving application's
routing policy. Raw regex case remains explicit in the expression, like Nancy 2;
composite literal/capture expressions follow the configured case policy.
Unicode literal comparison uses Rust lowercase mappings, which can differ from
.NET ordinal comparison on unusual characters.

The application base is an explicit, case-sensitive hosting boundary. `/mountain`
cannot match a `/mount` application. Context retains the original URI and exposes
`application_base()` and `expand_path("~/...")`; route templates/module prefixes
exclude the hosting base. Segments split before decoding, retaining encoded
slashes as data. Nancy 2's global StaticConfiguration becomes application-local
configuration; there is no mutable global routing policy.

`route_cache()` returns an immutable `Arc<RouteCache>` snapshot. Clones initially
share its process-local ID. Route, pipeline, resolver, matcher or configuration
changes create a new cache identity; existing snapshots and application clones
remain valid. Independently built applications have different IDs. `len` counts
compiled optional variants; `descriptions` exposes declared templates. IDs are
not stable across process restarts and are not instrumentation names.

`RouteMatcherFactory::compile` receives route metadata, the expanded variant,
configuration and an already configured default `RouteMatcher` for delegation.
It runs at startup or cache rebuild, never per request. `.matcher(factory)`
installs its compiled matchers. `MatchInput` offers the base-relative raw path and
decoded, normalized segments; returned `Parameters` contain decoded values.
Factories can return `RoutingError` to reject startup. Custom matchers run inside
the framework's path limits and should not block.

`.resolver(resolver)` installs a `RouteResolver`. It receives request metadata and
already matched candidates in default specificity order, and returns positions
from that candidate slice. It can reorder or filter them. Invalid/duplicate positions
and explicit resolver errors return empty 500 responses. The framework still checks
the effective HTTP method and evaluates predicates before running the selected
route's state factories, hooks and handler. Custom resolution never invokes a
second, shortcut dispatch path. Tests in `tests/route_config.rs` provide public
examples of matcher delegation, custom selection and snapshot isolation.
