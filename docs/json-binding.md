# JSON request bodies

```rust
use nancyrx::{BindingError, Context, Nancy};
use serde::Deserialize;
#[derive(Deserialize)]
struct Item { name: String, quantity: u16 }
let app = Nancy::new("/").post("/items", |ctx: &Context| -> Result<String, BindingError> {
    let item: Item = ctx.bind()?;
    Ok(format!("{}: {}", item.name, item.quantity))
});
```

Automatic binding selects JSON using Nancy 2's tagged Json.IsJsonContentType:
application/json prefixes, text/json, and media types ending in +json. Matching
ignores ASCII case and media parameters. UTF-8 charset parameters, including
quoted values, are accepted; other charsets are rejected. There is no body seek:
the bounded bytes collected from the native/custom HTTP body are parsed directly.

Nested models, arrays, primitive roots, optional nulls, enums/newtypes and custom
Serde Deserialize/deserialize_with conversions share the typed binding contract.
An object body's fields are overlaid by query values, then remaining route values,
matching Nancy's overwrite behavior and form > query > route precedence. Nested
overlays preserve unrelated body fields. Null optional-capture defaults do not
erase body values. Primitive and collection roots use the body; indexed collection
update policy is handled by BindTo. All scalar conversions use the existing
binder, including checked conversion of textual numbers into numeric fields.

JsonConfiguration defaults to a 1 MiB body limit and depth 128. Actual bytes are
checked before parsing; a lexical depth check ignores braces inside strings and
handles escapes before the recursive parser runs. The parser's built-in recursion
guard remains enabled; configurations above 128 fail at startup. At its own
recursion boundary the parser may reject an input before the configured ceiling.
Model collections also respect BindingConfiguration.max_collection. The native
transport's aggregate limit applies first.

Empty/whitespace JSON bodies, malformed/truncated JSON, trailing data, invalid
UTF-8 and duplicate object keys return safe BindingError responses. Model field
conversion/overflow/missing errors retain their field paths. Case variants that
would collapse to one model field are rejected. Messages omit payload snippets
and submitted values. Empty is distinct from null: null binds Option<T> to None
but fails a required model. Byte overflow uses 413; other parse/model failures use
400 and enter module/global OnError and status rendering as Binding failures.
Serialization casing/enum/null settings belong to the response serializer, rather
than changing request model names or silently omitting submitted values.
