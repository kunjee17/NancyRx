# Custom binding extensions

```rust
use nancyrx::{BindingError, BindingValue, Bindings, Context, Nancy};
use serde::Deserialize;
#[derive(Deserialize)]
struct User { name: String }
let bindings = Bindings::new()
    .alias::<User>("displayName", "name").unwrap()
    .body("application/x-name", |ctx| {
        let text = std::str::from_utf8(ctx.body())
            .map_err(|_| BindingError::field("$", "invalid_utf8"))?;
        Ok(BindingValue::Object([("displayName".into(), text.into())].into_iter().collect()))
    }).unwrap();
let app = Nancy::new("/").bindings(bindings)
    .post("/", |ctx: &Context| ctx.bind::<User>().map(|user| user.name));
```

Bindings is an immutable, cloneable extension registry. Registration methods
return a checked configuration result. Duplicate model types, exact media types,
aliases, naming conventions and converter paths fail explicitly. Use
replace_model/replace_body/replace_converter for intentional replacement of an
existing entry; replacement of a missing entry fails. Modifying a cloned registry
or application leaves the original unchanged. Root application policy applies to
included routes. Registries can also be supplied through the typed Environment.

`model::<T>(callback)` registers a synchronous typed model binder. `ctx.bind::<T>()`
uses it before default Serde binding. The callback may delegate to bind_query,
bind_form or bind_route to reuse a selected source. `bind_custom::<T>()` explicitly
requires a registered binder and supports domain types without Deserialize.
Missing custom binders return the safe missing_model_binder configuration error;
unsupported automatic media types still produce 415. Automatic/explicit source
binding now requires 'static model types for type-based selection.

`body(media, callback)` registers an exact media deserializer returning BindingValue
(serde_json::Value). Matching ignores media parameters and ASCII case. Explicit
user entries precede built-in form/JSON/XML/multipart selection, including a custom
replacement for application/json or multipart/form-data. Custom multipart media
replacement bypasses default multipart preparation; an explicit multipart() call
still invokes the standard parser. Custom deserializers receive bounded request
bytes and live request state. Their generic body limit comes from
BindingConfiguration; the outer transport limit always applies. Custom format
parsers must enforce any additional format-specific safety rules they require.

`alias::<T>(source, target)` maps a field-name component for one model type.
`naming::<T>(callback)` transforms source components before aliases are applied.
Form/query/route names are mapped before canonicalization and source merging, so
camel-case information is available to a naming callback and form > query > route
precedence survives alias collisions across sources. Body keys are mapped before
query/route overlays. Structural dots, brackets and collection indices remain
structural; alias targets are simple components. Ambiguous duplicate names within
one source fail rather than selecting a value by hash order. Serde's native
rename/alias attributes remain available for fresh models.

`converter::<T>(path, callback)` transforms an owned BindingValue for a field or
subtree. Paths use dotted components, `*` for one component and `$` for the root.
Children convert before their parent. The matching path with the most literal
components wins; lexicographically first path breaks equal-specificity ties.
Converted values then use the ordinary Serde contract, including custom model
Deserialize implementations. Errors retain the failing field path and omit raw
values; callback panics become opaque configuration failures. Transformed trees
respect binding depth/field/collection limits.

Existing-model updates normalize names first, then enforce exclusions,
allow-lists and no-overwrite before invoking converters on eligible updates.
Unmentioned/excluded existing values never pass through converters. Full custom
model binders are not used by bind_to/bind_with: those APIs retain the raw update
tree and field policy so model callbacks cannot bypass exclusions. Use purpose-built
binding DTOs for existing-model updates, as documented in binding-policy.md.

Every callback sees the current context, environment, captures, headers,
request-local extensions and dependency scope. No replacement request context is
created for an extension. Callbacks are synchronous, following Nancy 2's binding
interfaces; perform asynchronous work in async hooks and store its result in
request state. Reentrant binding of the same model/source is detected per request
with a bounded guard, including panic cleanup. Registering an unrelated model's
extensions leaves the built-in binding behavior of other models unchanged.

The external-module fixture registers its own model binder, body format, alias
and converter from a separately compiled crate; integration tests exercise them
through the same public application boundary.
