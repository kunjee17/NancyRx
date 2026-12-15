# Application and request lifetimes

Plain `Nancy::new` remains sufficient for hello world. Use `bootstrap()` when
startup or request lifetime hooks are needed:

```rust
use nancyrx::{Cleanup, Nancy};
let app = Nancy::new("/").get("/", || "Hello")
    .bootstrap()
    .initialize(|_app| Ok(Cleanup::default()))
    .startup(|app| { assert_eq!(app.routes().len(), 1); Ok(Cleanup::default()) })
    .request_start(|info| { info.insert(42u32); Ok(()) })
    .request_end(|_info| Ok(()))
    .build().unwrap();
```

Initializers run in registration order and can adjust the builder. Startup hooks
then run once against the resulting application/cache. Both return `Cleanup`
guards. Completed steps dispose in reverse order on partial failure or when the
last application clone and outstanding request future are dropped. A startup
error returns `LifecycleError`; the application is never made available to serve.
Factories/catalog construction remain explicit Rust registration, not reflection.

Each call runs request-start hooks before dispatch, including 404/405 and invalid
requests. `RequestInfo` exposes original metadata, immutable environment and typed
extensions propagated to normal context. A start error skips dispatch and returns
empty 500. End hooks run in reverse order after completion or cancellation, before
application cleanup. End errors produce a generic diagnostic and do not recursively
change a completed response. User panics retain normal Rust unwinding semantics.
Callbacks are synchronous in this increment; async/cancellation contracts extend
these lifetimes in #25. Application resources can use normal Rust ownership and
`Cleanup::new` for explicit disposal. `Application` is a cloneable Tower service
and supports Browser/native hosting through the existing public boundaries.
