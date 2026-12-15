# Declarative and fluent validation

```rust
use nancyrx::{Nancy, Rules, TextRule, Validators};
use serde::Deserialize;
#[derive(Deserialize)]
struct User { name: String, age: u8 }
let rules = Rules::<User>::new()
    .text_field("name", |u| &u.name, [
        TextRule::Required, TextRule::Length { min: 2, max: 40 },
    ]).unwrap()
    .range("age", |u| u.age, 18, 120).unwrap()
    .message("name", "required", "Please enter your name");
let validators = Validators::new().register("user", rules).unwrap();
let app = Nancy::new("/").validators(validators)
    .post_validated("/users", |user: User| format!("Hello {}", user.name));
```

Rules implements the independent Validator contract. Declarative TextRule arrays
and fluent required/length/pattern methods use the same implementation; range
provides inclusive numeric comparisons. Required rejects empty/whitespace text.
Length counts Unicode scalar values, so emoji count once; this deliberately
adapts .NET UTF-16 length. Pattern compiles once at configuration time, matches
the whole string, and accepts empty text unless Required is also present. Rust
regex syntax excludes .NET backreferences and lookaround. Invalid patterns,
inverted lengths/ranges and unordered numeric bounds fail at configuration time.
Numeric NaN input fails a range. Use typed Deserialize/binding to reject values
that cannot be represented before validation.

include composes rule sets; when conditionally applies one. nested validates a
child model; each validates a collection and produces `items.0.name` errors.
optional skips an absent child and required_option can require its presence.
All applicable rules run and multiple failures are retained, in declaration order.
rule supplies a predicate over the whole model and ValidationContext, covering
cross-field comparison and custom value rules; use field `$` for model failures.
custom accepts a full result for adapters to existing validation libraries or
model-owned validation methods. Implement Validator directly for an independent
external integration. Panics, locale translation and report limits use the core
registry's policy.

message overrides errors produced by preceding rules for a field/code; localization
runs afterwards. Field paths and codes stay stable when display text changes.
RuleDescription exposes field, code, message and built-in parameters through
Rules.descriptions and Validators.describe::<T>(). Nested descriptions use dotted
paths, with `*` for collection indices. Conditional descriptions list potentially
applicable rules; custom callbacks have no inferred description. Independent
Validator implementations may override describe to publish their own metadata.

An extension crate should export an install function accepting and returning
Validators and register its model type explicitly. The external-module fixture
does this without CLR assembly scanning. Missing validators default to a safe
`missing_validator` 500; explicit allow_unregistered changes that policy. An empty
Rules set is an explicitly registered, always-valid validator.

Nancy 2.x's DataAnnotations property adapters map to typed TextRule/range rules;
IValidatableObject maps to custom or Validator. FluentValidation composition maps
to include/when/nested/each and predicates. Arbitrary .NET attributes and binary
FluentValidation assemblies require Rust adapters using those public contracts.
Sources: [DataAnnotations](https://github.com/NancyFx/Nancy/tree/v2.0.0/src/Nancy.Validation.DataAnnotations),
[FluentValidation](https://github.com/NancyFx/Nancy/tree/v2.0.0/src/Nancy.Validation.FluentValidation)
and their corresponding pinned test suites in the parity inventory.
