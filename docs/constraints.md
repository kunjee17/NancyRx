# Route constraints

`Nancy::new("/").get("/users/{id:int}", handler)` matches an Int32 value;
failed conversion rejects that route candidate, allowing an unconstrained fallback.
`ctx.params["id"]` retains original text, and `ctx.params.typed::<i32>("id")`
returns the converted value without reparsing. Replacing text clears its typed value.
Names are case-insensitive. Invalid names, arguments, intervals and date formats
fail during startup; matching failures return 404 if no other candidate succeeds.

| Constraint | Converted value and boundary contract |
| --- | --- |
| `int`, `long` | Signed 32/64-bit integers; signs and surrounding whitespace accepted; overflow rejects |
| `decimal` | `Decimal`, invariant decimal point/group separators/trailing sign; exact 96-bit coefficient and scale up to 28 |
| `guid` | `Uuid`; simple, hyphenated, braced and URN input forms |
| `bool` | `bool`; case-insensitive true/false with surrounding whitespace |
| `alpha` | `String`; nonempty Rust Unicode alphabetic characters |
| `datetime` | `RouteDateTime`: ISO date, local date/time, or RFC3339 offset date/time; years 1–9999 |
| `datetime(format)` | `RouteDateTime`; common .NET date tokens or explicit chrono `%` formats |
| `min(n)`, `max(n)`, `range(a,b)` | `i32`, inclusive bounds |
| `minlength(n)`, `maxlength(n)` | `String`, inclusive UTF-16 code-unit bounds |
| `length(n)`, `length(a,b)` | `String`, 0–n or a–b UTF-16 code units, inclusive, matching Nancy 2 |
| `version` | `RouteVersion`, 2–4 nonnegative Int32 components |

Constraints also work inside composites such as `/{major:int}.{minor:int}`.
Use raw URL values with `Url::route`; encoded slashes in formatted dates stay
within their segment. Register custom factories before routes using them:

```rust
use nancyrx::{Constraint, ConstraintValue, Nancy};
let app = Nancy::new("/")
    .constraint("positive", |args| {
        if !args.is_empty() { return Err("no arguments expected".into()); }
        Ok(Constraint::new(|raw| {
            let value = raw.parse::<u32>().ok()?;
            (value > 0).then(|| ConstraintValue::new(raw, value))
        }))
    })
    .get("/{id:positive}", || "positive");
```

A factory receives argument strings once per compiled route; its matcher returns
a typed `ConstraintValue` or `None`. Built-in names are reserved and duplicate custom
names fail. Included modules retain their compiled constraints without recompilation.
Application clones share matchers. User matchers run synchronously and must not block.

Rust differences are explicit: default dates use deterministic ISO parsing rather
than Nancy's process culture. Common .NET tokens cover year, month/day names,
numeric date/time parts, AM/PM, milliseconds and quoted literals; use chrono formats
for other layouts. Decimal values requiring precision loss are rejected instead
of rounded. GUID hexadecimal X notation is unsupported. Rust's Unicode alphabetic
classification may differ from .NET `Char.IsLetter`; length retains .NET UTF-16 units.
Typed values use Rust types while indexed values retain the original input text.
