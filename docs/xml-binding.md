# XML request binding

```rust
use nancyrx::{BindingError, Context, Nancy};
use serde::Deserialize;
#[derive(Deserialize)]
struct Item { #[serde(rename = "@id")] id: u32, name: String }
let app = Nancy::new("/").post("/items", |ctx: &Context| -> Result<String, BindingError> {
    let item: Item = ctx.bind()?;
    Ok(format!("{}: {}", item.id, item.name))
});
```

Automatic media selection follows Nancy 2's XmlBodyDeserializer: application/xml,
text/xml and application/vnd...+xml, with case-insensitive matching and UTF-8
charset parameters. Other structured XML suffixes can be registered as custom
body adapters. Request XML is UTF-8/XML 1.0; other declaration encodings/versions
are rejected. XmlConfiguration.encoding_enabled belongs to XML output policy,
and does not enable legacy encodings for untrusted input.

Elements map to field names; attributes use Serde names such as `@id`. Text with
attributes/child elements is available through `$text`. A text-only node maps to
its string. Repeated sibling elements become ordered collections; a single sibling
also binds Vec<T> as one item. An empty element can bind an empty string or a
defaulted empty struct. Wrap root collections in a model with a named element
field (`#[serde(rename="item")] items: Vec<Item>`), matching normal XML serializer
wrappers. Commas in XML text stay part of one item. Entity references and CDATA
text preserve decoded contents.

Namespace prefixes are matched by local name; namespace declarations are omitted
from model fields. Namespace URI/XSD validation is outside this adapter. Same-local
name siblings remain multiple values, so scalar targets fail rather than silently
selecting one. Serde rename/alias, enums/newtypes and custom Deserialize conversions
replace .NET XmlSerializer attributes/converters. Mixed-content ordering, namespace
identity and xsi:nil semantics require an explicit custom model/body adapter;
`$text` supplies textual content, and missing optional fields remain None.

An XML value tree feeds the same checked scalar, field-error and source-overlay
contract as form/JSON binding. Query then route values override object fields while
preserving other XML fields. XML collection text uses single-item semantics.
Conversions never use ambient culture; invalid/missing fields return safe errors.

A complete safety scan precedes model conversion. It rejects every DTD (including
external/internal declarations), unknown general entities, forbidden XML 1.0
characters, unmatched/truncated tags, extra roots and text outside the root.
Only predefined XML entities and valid character references are allowed. There is
no custom entity resolver, file I/O or network fetch in the adapter. XML payloads
are never interpreted as filesystem paths. Processing instructions are inert data.

XmlConfiguration defaults to 1 MiB and depth 64. Bytes are checked before scanning;
empty/self-closing tags count toward the same depth boundary as ordinary tags.
Depth configurations above 128 fail at startup to keep model recursion bounded.
Collection limits also apply to typed and dynamic model arrays. Parsing and
conversion errors use BindingError JSON responses (400, or 413 for byte overflow)
and enter module/global OnError and status rendering without echoing input values.
The outer transport byte limit continues to apply to nonseekable/chunked requests.
