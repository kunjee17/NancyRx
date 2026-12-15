# Binding into existing models

```rust
use nancyrx::{BindingConfig, BindingError, Context, Nancy};
use serde::{Deserialize, Serialize};
#[derive(Default, PartialEq, Serialize, Deserialize)]
struct User { id: u32, name: String }
let app = Nancy::new("/").post("/users", |ctx: &Context| -> Result<String, BindingError> {
    let mut user = User { id: 42, name: "Existing".into() };
    let report = ctx.bind_to(&mut user, BindingConfig::default().exclude("id"))?;
    Ok(format!("{}: {} changes", user.name, report.changed_fields.len()))
});
```

`bind_to(&mut model, config)` updates an existing value and returns BindingReport.
`bind_with::<T>(config)` starts from T::default() and returns `(model, report)`.
The report lists changed/skipped field paths and explicitly ignored errors; it is
also available as a request extension. Plain `bind::<T>()` retains its existing
Serde-required-field contract and requires no Serialize/Default/PartialEq bounds.

BindingConfig follows Nancy 2's Overwrite=true, BodyOnly=false, IgnoreErrors=false
defaults. `no_overwrite()` fills values equal to the corresponding serialized
T::default() values while preserving nondefaults. Existing array elements without
a counterpart in T::default() use zero/false/empty/null defaults. Rust Default
replaces .NET reflection's type-default construction. Body-only ignores query and
route fields; with no body it leaves the model untouched. Optional route captures
that were absent do not clear existing model values.

Exclusions are applied to the raw update tree before conversion. `exclude("id")`
protects that field name at any depth. Dotted paths such as `address.server_id` and
wildcards such as `items.*.id` protect nested values; excluding a parent protects
its subtree. `allow_only(["name", "address.city"])` further restricts updates.
Matching ignores ASCII case and uses serialized model names. Unknown fields are
skipped and reported. Fresh binding still supports Serde aliases; existing-model
updates use canonical serialized names, or explicit naming adapters. Bad values
in excluded fields cannot trigger conversion errors or change protected values.
Form, query, route, JSON, XML and prepared multipart fields share this policy.

Nested objects merge without clearing unmentioned fields. Collections default to
MergeByIndex, preserving trailing rows and existing values within updated rows.
Bracket/underscore indices select actual existing positions; contiguous new rows
may append, while index gaps fail without allocating holes. This differs from the
compact sparse-index behavior of fresh list binding. Set
`collections: CollectionUpdate::Replace` to explicitly remove trailing rows for a
supplied array (including clearing with an empty array). Protected fields in
retained rows remain protected. New object/row fields must satisfy Serde's required
fields or declare `#[serde(default)]` when excluded values need application defaults.

Ordinary failure is atomic: the existing model is assigned only after the entire
candidate converts successfully. With ignore_errors=true, valid independent
operations are applied in deterministic traversal order and failures are returned
in the report. This extends Nancy's partial-update behavior with visible errors.
Cross-field/custom Deserialize constraints can reject an individual operation;
model validation is a separate step. Malformed rich bodies can be ignored with a
reported error and query/route fallback, respecting BodyOnly. Transport failures,
unsafe XML and resource limits are never ignored. Multipart HTTP parsing still
rejects malformed requests before handlers.

Updates use owned, value-based Serde DTOs with Serialize + DeserializeOwned +
Default + PartialEq. Before updating, a round-trip check rejects models whose
existing values would be lost, such as nondefault `#[serde(skip)]` fields. Such a
model/configuration error produces a safe 500 and leaves the model unchanged.
Models should have lossless serialization and meaningful value equality; this
API reconstructs the DTO and does not preserve object/reference identity. Keep
opaque application resources in request dependencies rather than binding them as
DTO fields. This is an explicit Rust adaptation of Nancy's reflection-based member
assignment. Exclusions protect represented DTO values; they do not make a lossy
serializer suitable for updating a domain object.

BindingConfiguration bounds planned operations by max_fields and collection
growth by max_collection, including the ignore-errors path. Limit failures use
413. Model conversion failures use the existing safe field-error contract and
module/global error pipelines. Invalid application policy paths are configuration
errors, never a partially applied update.
