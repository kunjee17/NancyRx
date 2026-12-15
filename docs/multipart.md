# Multipart forms and uploaded files

```rust
use nancyrx::{BindingError, Context, Nancy};
let app = Nancy::new("/").post_async("/upload", |ctx: Context<'static>| async move {
    let data = ctx.multipart().await?;
    Ok::<_, BindingError>(format!("Received {} files", data.files.len()))
});
```

Multipart requests are prepared after bounded body collection and transport-error
handling, before application Before/route selection. Invalid forms enter global
OnError as Binding failures; valid forms expose their text fields to ordinary
`ctx.bind::<Model>()`, with form > query > route precedence. Repeated text fields
retain order. Files are separate from model fields, accessible through the owned
Arc<MultipartData> returned by `ctx.multipart().await`.

Each UploadedFile exposes the field name, original untrusted filename, parsed
content type, sanitized `filename()`, immutable `bytes()` and an independent
`reader()` cursor. Files and fields retain wire order within their categories.
File bodies preserve arbitrary binary bytes; text fields require UTF-8. Missing
or malformed/empty/oversized boundaries, incomplete parts and malformed headers
produce safe 400 field errors. Quoted boundaries are supported.

Filenames are metadata. The sanitized name has a fixed prefix, no path separators
or colon, a bounded ASCII basename and a fallback for empty/dot names. `safe_path`
joins only this private sanitized name to an application directory. The framework
does not write files. Applications should choose storage identifiers and collision
policy when persisting uploads; the original filename is never used as a path.

MultipartConfiguration defaults: 8 MiB aggregate bytes (including framing), 128
parts, 4 MiB per file and 64 KiB per text field. Limits count received bytes and
parts rather than trusting Content-Length. Byte/part excess produces 413 through
the Binding error contract. The independent transport aggregate limit applies
first. Part-count configuration is capped at 1024; all limits must be positive.

This increment buffers bounded request bytes and owned part contents in memory.
It accepts native chunked/nonseekable bodies, without seeking or creating spool
files. It is not a streaming upload-to-disk API. Collection and parsing futures
are cancellable; dropping a request releases buffers, readers and parser state.
Escaped user Arc/file/reader clones keep their own bytes until dropped. Successful
and failed parsing are cached for the current body/content type, shared by ordinary
context clones. If module middleware changes multipart bytes or their content type,
call `multipart().await` again before synchronous bind; stale prepared data is
rejected instead of being reused.

The parser uses [multer](https://docs.rs/multer/latest/multer/) with explicit size
constraints and additional framework part/filename rules. No default parser limit
is relied upon. Existing form/JSON/XML and optional macro behavior remain shared.
