# Request culture and localized resources

Configure supported cultures explicitly. Selection follows Nancy 2.x: form
`CurrentCulture`, the highest-weight `Accept-Language` entry, typed session
culture, cookie `CurrentCulture`, then the configured default. Unsupported values
fall through to the next source. An unsupported highest-weight language falls
through to the next convention, matching Nancy, rather than selecting a lower
header preference. Invalid quality parameters are ignored; zero weights are
excluded and equal weights retain their order. Culture names are normalized.

```rust
use nancyrx::{Browser, Context, Cultures, Nancy, TextResources};
# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let cultures = Cultures::new(["en", "fr", "fr-CA"], "en")?;
let texts = TextResources::new("en")?
    .insert("en", "greeting", "Hello")?
    .insert("fr", "greeting", "Bonjour")?;
let app = Nancy::new("/").cultures(cultures).text_resources(texts)
    .get("/", |ctx: &Context| ctx.text("greeting").map(|text| text.unwrap_or_default()));
Browser::new(app).get("/").header("accept-language", "fr-CA")
    .send().await?.assert_body("Bonjour");
# Ok(()) }
```

`path_culture()` opts into consuming a supported first path segment, after the
application base. Query strings and `ctx.original_uri()` are preserved through
path rewriting and extension negotiation. Custom named conventions run before
the built-ins; `sources` sets an explicit order. URL-encoded/multipart form inputs
reuse existing binding limits and failure handling. Cookie input uses the native
`cookie` parser. Duplicate culture cookies are ignored.

`ctx.culture()` returns typed `RequestCulture`. Locale and `CultureFormatting`
settings are per request. `format_decimal` preserves Rust Decimal's precision
and scale while selecting the configured decimal separator. Grouping and date
patterns are metadata for application formatters. This does not alter the Rust
number/ISO date binding rules or mutate a process-global locale. Without culture
configuration, the typed accessor uses an explicit validation locale or `en`.
`SessionCulture` is the provider hook used by session integration.

Views try the exact culture, language suffix and the normal view name. Selected
`RequestCulture` takes precedence; the earlier standalone `ValidationLocale`
hook remains available. MiniJinja exposes `Context.Culture` and `text('key')`.
The text helper returns an ordinary escaped string, with the key as its missing
value fallback. Compiled view programs never retain culture or rendered texts.

`TextResources` accepts explicit entries, JSON objects of string values, and
named `TextResourceProvider` implementations. At each culture level, custom
providers run before registered entries; exact/parent cultures precede the
configured default and its parents. `ctx.text` returns `None` for a missing key.
Provider results are request-local and size-bounded. Errors and panics use the
rendering error pipeline.

`ctx.format_text("greeting", &arguments)` uses native MiniJinja named placeholders
such as `Hello {{name}}`, with strict missing variables, source/output limits and
fuel. We do not maintain another formatting language. Format output is plain
text; passing it into a view receives the view engine's normal HTML escaping.
Missing resources or invalid formats return errors. For `.resx` migration, use
JSON resources and named MiniJinja placeholders, or implement a provider for an
existing resource store. No .NET runtime or binary `.resx` execution is claimed.
