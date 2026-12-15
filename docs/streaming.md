# Streaming responses

```rust
use nancyrx::{Nancy, Body, Response};
use hyper::body::Bytes;
let app = Nancy::new("/").get("/stream", || {
    Response::new(Body::stream(futures_util::stream::iter([
        Ok::<_, std::io::Error>(Bytes::from_static(b"one")),
        Ok(Bytes::from_static(b"two")),
    ])))
});
```

Body::new retains a buffered Bytes body without an extra box. Body::stream owns a
Send stream and forwards data only as the transport polls it; it never collects
the stream. Body::from_http adapts an external HTTP body. Generic HTTP Response
values also implement IntoResponse, preserving previous Full<Bytes> handler usage.
Code constructing the public Response alias directly should now use Body::new.

Body::factory delays an owned stream factory until the first body poll; HEAD never
invokes it. A factory may fail or panic; that terminates the body rather than
creating a second response after headers. file(path, content_type) checks metadata
before headers, maps missing files to 404 and permission denial to 403, then opens
and reads the file lazily in 64 KiB chunks. A deletion/read failure after metadata
is a body failure after headers. Configure safe resource roots before supplying
untrusted paths; static root-path policy belongs to milestone 7.

Unknown-length streams use HTTP/1 chunking. Known file lengths are advertised;
HEAD uses a known size or an explicit Content-Length without reading a stream and
does not invent length zero for unknown bodies. Bodyless status rules still apply.
materialize(response, maximum_bytes) explicitly collects a body within a checked
limit, removes transfer encoding and records its length. Browser returns Body
errors rather than panicking on failed response collection.

Streaming responses retain the request cancellation guard through transmission.
Parent cancellation and deadlines wake pending body polls and release resources.
Completion, failure, HEAD suppression and dropped/disconnected bodies release the
owned stream. Buffered responses retain existing completion behavior. Request
lifecycle callbacks describe handler completion, while body ownership controls
stream resource lifetime. Failures before headers can use OnError; after headers
the host terminates the body/connection, since its status has already been sent.

Tests cover demand-bounded large streams, factory laziness, materialization limits,
deadlines/cancellation, file deletion and exact native HTTP chunks/early disconnect.
Reference: Nancy 2.x StreamResponse, GenericFileResponse and MaterialisingResponse.
