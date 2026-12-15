# Responses and negotiation

```rust
use nancyrx::{Nancy, negotiate, Json, Context};
use serde::Serialize;
#[derive(Serialize)]
struct User { name: String }
let app = Nancy::new("/")
    .get("/users", || negotiate(User { name: "Nancy".into() }))
    .get("/explicit", || Json(User { name: "Nancy".into() }))
    .get("/configured", |ctx: &Context| ctx.json(&User { name: "Nancy".into() }));
```

Plain strings and explicit Response values retain their existing behavior.
Json and Xml always select their own representation and bypass Accept processing.
text, html, encoded_text, redirect and attachment provide explicit formatters;
ResponseBuilder applies caller status/headers/content type. Text supports UTF-8,
UTF-16LE without BOM and checked ISO-8859-1. JSON/XML are UTF-8. XML uses an explicit
`model` root, escaped text and Serde's XML mapping. Redirect exposes 301, 302, 303,
307 and 308; relative locations are retained. Attachment quotes/escapes an ASCII
fallback filename and emits an RFC 5987 UTF-8 filename*. Untrusted filenames
never become response header line breaks. URL expansion can use the existing Url
helper before redirect.

Serializers is an immutable environment component installed with Nancy.serializers.
Context.json/xml and negotiation use its checked typed converters and media
serializer factories. A converter maps a domain model to serde_json::Value; a
serializer maps that value to wire bytes. User serializers replace the built-in
JSON/XML factories only through replace_serializer; duplicate entries and missing
replacement targets fail explicitly. Typed converters have the same checked
replacement behavior. Included routes use root configuration; clones are isolated.
Callbacks receive live request state. Errors, panics and recursive conversion
produce bounded Rendering errors through OnError without exposing submitted data.

Serde controls field naming/renaming, enums, collections, nulls and value objects.
Its Serialize/Deserialize implementations can be shared by binding and response
formatting. Separate Bindings converters adapt input to domain types when the wire
representation differs; output-only converter callbacks are never run on untrusted
input. Dates are explicit domain/Serde representations, rather than automatic CLR
DateTime or Microsoft `/Date(...)` conversion. JSON maps are deterministically
ordered by serde_json's default map implementation. XML namespace, mixed-content
and enum limitations follow the documented quick-xml/Serde contract. These are
intentional Rust wire-format adaptations, not binary .NET serializer compatibility.

negotiate owns the model, then selects a representation before module After hooks.
It supports exact media types, quality values, wildcard ranges, vendor +json/+xml
types and custom ResponseProcessor implementations. Processors match both the
model and media; model match precedes media match, and registration order breaks
ties. Process may decline with None so the next candidate can try. Errors enter
the module/global error pipeline and skip After. Explicit responses bypass this
entire selection. No acceptable representation produces 406 with Vary: Accept.

For each concrete representation the most specific Accept range determines its
quality, including q=0 exclusions. Quality and client header order precede processor
ranking. Missing Accept defaults to HTML followed by */*; the default HTML boost
adds 0.2, capped at 1, while preserving explicit q=0. Malformed entries are ignored;
a malformed nonempty header with no valid entries produces 406. Headers over
16 KiB or 128 ranges produce 406. This bounds parsing and avoids silently losing
late exclusions. Processor media declarations are concrete and checked at startup.

NegotiationConfiguration controls blank coercion, HTML boosting, opt-in legacy
browser coercion, custom coercion callbacks and URL extensions. The original
header remains visible to handlers. Legacy browser coercion never revives an
explicit HTML q=0. Default .json/.xml and processor mappings try the stripped
route first. If it cannot select a route, literal routing is restored; a handler
that intentionally returns 404 is never called twice. Unknown extensions are
ordinary path text. Context.original_uri retains the original path/query, while
Context.uri reflects the selected route. Extension-selected media overrides
Accept. Disable extensions when literal suffix routing should always win.

Negotiator.for_media supplies a specific model with fallback to the default;
allowed restricts media ranges, full_negotiation restores */*, and view carries a
named view for a rendering processor. Named views do not pretend to render before
an engine is installed. status/header apply after representation selection;
caller metadata wins and existing Vary entries are retained. Link headers advertise
compatible alternate extension mappings without overwriting caller Link values.

Sources: pinned Nancy v2.0.0 [formatters](https://github.com/NancyFx/Nancy/blob/v2.0.0/src/Nancy/FormatterExtensions.cs),
[negotiation](https://github.com/NancyFx/Nancy/tree/v2.0.0/src/Nancy/Responses/Negotiation),
[coercions](https://github.com/NancyFx/Nancy/blob/v2.0.0/src/Nancy/Conventions/BuiltInAcceptHeaderCoercions.cs)
and their fixtures. Tests: formatters, serializers and negotiation integration suites.
