# Validation contracts

```rust
use nancyrx::{Nancy, Validators, ValidationResult, ValidationError};
use serde::Deserialize;
#[derive(Deserialize)]
struct User { name: String }
let validators = Validators::new().check::<User>("name", |user, _| {
    ValidationResult::new(if user.name.trim().is_empty() {
        vec![ValidationError::new("name", "required", "Please enter your name")]
    } else { vec![] })
}).unwrap();
let app = Nancy::new("/").validators(validators)
    .post_validated("/users", |user: User| format!("Hello {}", user.name));
```

Validators explicitly registers named, typed validators. Multiple validators run
in registration order and retain multiple errors for a field. Register accepts
the independent `Validator<T>` trait; check accepts a closure. Configuration is
checked at registration, including custom validate_configuration methods.
Duplicate names fail; replace requires an existing name and preserves its order.
Cloned registries and applications are isolated. Root configuration applies to
included routes and can also be provided through Environment.

`ctx.validate(&model)` returns a ValidationResult; `ctx.bind_validate::<T>()`
combines binding and validation and returns ModelError. A result returned as a
response is JSON, 200 when valid and 422 when invalid. Binding failures retain
their binding status (normally 400). Missing validators produce a structured
500 with code `missing_validator`; allow_unregistered explicitly permits them.
Explicit validation never runs during ordinary bind calls.

post_validated and route_validated bind and validate before calling the business
handler. Both accept a model-only callback or `(model, &Context)`; their async
variants accept a model-only callback or `(model, Context<'static>)`. Invalid
input skips that callback entirely. Ordinary route handlers can instead use `?`
with ModelError, BindingError or ValidationFailure. Typed failures in Before and
After hooks retain their structured reports and enter OnError; an OnError
failure terminates with 500 without recursively invoking error hooks.

Errors contain field, code and a custom message. `$` denotes a model error;
prefixed composes nested paths such as `address.city` or `items.0.name`.
errors_for performs ASCII case-insensitive field lookup. ValidationFailure can
override the default 422 status. Request extensions retain the last result and
failure for application hooks. Messages are application-controlled: do not put
secrets or raw submitted values in them.

ValidationContext provides request state and locale. default_locale sets `en` by
default; a ValidationLocale request extension overrides it, and
validate_with_locale supplies an explicit value. localize receives the locale
and each error and may return a translated message or None to retain the custom
message. Validators remain independent of the later request-culture feature.

Callback and localizer panics become safe structured configuration failures.
Recursive validation of the same model type/request is bounded and rejected.
max_errors defaults to 1024; reaching the cap before remaining validators have
run sets truncated. A truncated result is invalid even with no errors. Validator
implementations should bound their own work and allocations before returning;
the registry cap bounds the retained report, not arbitrary callback execution.

This adapts Nancy 2.x's model-validator factory, composed validator and field/model
result contracts using explicit Rust registration rather than CLR scanning.
Sources: [core validation](https://github.com/NancyFx/Nancy/tree/v2.0.0/src/Nancy/Validation)
and [tests](https://github.com/NancyFx/Nancy/tree/v2.0.0/test/Nancy.Tests/Unit/Validation).
