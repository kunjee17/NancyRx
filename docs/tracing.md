# Request tracing

Tracing is disabled by default. Install a bounded store explicitly:

```rust
use nancyrx::{Context, Nancy, RequestTracing};
let traces = RequestTracing::new(128)?;
let app = Nancy::new("/").tracing(traces.clone())
    .get("/users/{id}", |ctx: &Context| {
        ctx.trace(|| "cache.hit");
        "ok"
    }).route_name("user");
# Ok::<(), nancyrx::ConfigurationError>(())
```

`Context::trace` evaluates its closure only for a traced request. Labels must be
short ASCII identifiers; this is a checkpoint API, not a payload logger. Each
request has at most 32 events, and the store holds at most 1024 requests. Events
include monotonic elapsed times, lifecycle phases and completion/cancellation.
Streaming responses finish on body completion, error or drop. WebSocket tracing
ends at the HTTP upgrade; frames are outside the HTTP trace.

Trace IDs are generated locally and returned as `x-request-id`; an incoming
header cannot select the ID. Records include normalized route templates and
names, method and status. Headers, query strings, captured route values, body
content and exception messages are omitted. Route names and checkpoints are
application-controlled, so do not put secrets in them.

`records()` returns a snapshot, `clear()` removes retained records, and
`set_enabled(bool)` changes capture for new requests. Existing captures finish.
An optional observer receives completed records outside the store lock; observer
panics cannot break the response. The optional `tracing` Cargo feature emits a
safe completion summary to the application's subscriber. The library installs no
global subscriber. These bounds apply to retained framework data; application
observers remain responsible for their own work and storage.
