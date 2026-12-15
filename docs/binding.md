# Typed route, query and form binding

```rust
use nancyrx::{BindingError, Context, Nancy};
use serde::Deserialize;
#[derive(Deserialize)]
struct User { name: String, age: u8, #[serde(default)] enabled: bool }
let app = Nancy::new("/").post("/users", |ctx: &Context| -> Result<String, BindingError> {
    let user: User = ctx.bind()?;
    Ok(format!("{} is {}", user.name, user.age))
});
```

`bind::<T>()` uses Serde DeserializeOwned models. URL-encoded form fields win
over query values, which win over route captures, following tagged Nancy 2's
DefaultBinder/GetDataFields and first-wins dictionary merge. Explicit helpers
`bind_route`, `bind_query` and `bind_form` read only their selected source.
`bind_form` explicitly interprets bounded bytes as URL-encoded fields. Automatic
body selection accepts application/x-www-form-urlencoded, [JSON](json-binding.md) and [XML](xml-binding.md);
unsupported nonempty bodies produce 415. UTF-8 charset parameters
are accepted; unsupported charsets and malformed percent encodings produce 400.

Names match model fields ignoring ASCII case; Rust snake_case names stay native.
Serde rename/alias attributes express other names. The .NET camel-to-Pascal
reflection transformation is unnecessary for Rust fields. Distinct keys in one
source that canonicalize to the same field are rejected, avoiding hash-order
ambiguity. Exact repeated keys retain wire order and bind to Vec values. A scalar
rejects repeated values, except the conventional boolean true/false checkbox pair
(in either order) which binds true. Boolean true/on/1 and false/off/0 are supported
without culture-dependent parsing. Missing defaulted booleans remain false.

Use dotted or bracket names for nested objects (`user.name`, `user[name]`).
Collections support repeated `tags=x&tags=y`, `tags[]=x&tags[]=y`, comma-delimited
values, indexed `items[2].name` / `items_2.name`, and Nancy's top-level list forms
`name[2]=x&age[2]=3` or `name_2=x&age_2=3`. Sparse numeric indices sort numerically
and compact, without allocating holes. Both index spellings normalize together.
Conflicting scalar/object shapes are rejected. Tuple/custom deserialization uses
Serde's visitor contracts; enums and newtypes can define their own conversions.

Missing fields and present empty strings remain distinct: Option<String> can be
None or Some(""). Required missing fields fail with `required`; an empty integer
fails conversion. Use `#[serde(default)]` for application defaults. Unlike Nancy's
reflection binder, Rust does not silently discard every empty field or invalid
conversion. Primitive numeric overflow, nonfinite floats and malformed booleans
produce explicit errors. Decimal/date/identifier models can use Serde conversions.

BindingError carries field paths and stable error codes, never submitted values.
Returning it directly or as a route Result produces a JSON 400 (413 for a body
limit, 415 for unsupported media) through module/global OnError and status policy.
Nested error paths identify the failing field/index. Explicit RequestError Result
values now also retain their stage/status; other Display errors remain Handler
failures. A handled error page replaces the default safe field-error response.
Result error types require 'static for typed framework-error classification.

BindingConfiguration defaults: form body 1 MiB, 1024 fields, 32 path segments,
1024 collection elements. Field names are at most 1024 bytes; numeric indices are
0..=65535. Configure limits through Environment; depth is capped at 64 and a
collection limit at 65536. Collection parsing stops after the first excess item.
Native transport also applies its aggregate limit before binding. Malformed query
translation rejects before route callbacks, as it did before typed binding.
JSON is also used for the internal value tree and public error envelopes.
Multipart text fields and file bodies are covered in [multipart](multipart.md).
