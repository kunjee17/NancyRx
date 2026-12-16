# Optional operator dashboard

Enable the `diagnostics` Cargo feature, then install an explicit wrapper. It is
disabled by default. Enabling without a password returns 503 on its reserved
prefix. A configured password must be at least 12 bytes; use a unique secret.

```rust
# #[cfg(feature = "diagnostics")]
# fn install(crypto: nancyrx::Cryptography, password: &str) -> Result<(), Box<dyn std::error::Error>> {
use nancyrx::{Diagnostics, Nancy};
let service = Nancy::new("/").get("/", || "hello")
    .diagnostics(Diagnostics::new(crypto).enabled(true).password(password)?)?;
assert_eq!(service.path(), "/_Nancy");
# Ok(()) }
```

The dashboard has Information, Traces, Configuration and Interactive sections.
Information exposes component type names, routes, view engines and feature flags,
not arbitrary component values. Configuration permits tracing enable/disable and
trace clearing only. Hosting, routing, keys and authentication remain startup
settings. Restart reconstructs these settings and invalidates operator sessions.

The wrapper uses a separate Nancy environment, authentication and CSRF boundary.
Application identities and sessions do not authorize operators. HTTPS is required
by default, including verified proxy TLS when explicitly configured on the app.
`allow_http()` is an explicit local development/test option. Password verification
uses a salted PBKDF2 hash, with one concurrent verification slot. Operator tickets
are encrypted, server-revocable, sliding-expiry cookies (15 minutes by default),
HttpOnly, Secure and SameSite Strict. The default session cap is 64; login while
verification is busy returns 429. Logout revokes the ticket. Keep encryption keys
outside source control, as for ordinary application cookies.

Configure prefix, cookie name and expiry with `DiagnosticsConfiguration` before
installation. Enabled literal route conflicts are rejected at startup. Treat the
prefix as reserved, including when enabling a disabled installation later.
`DiagnosticsService::set_enabled(false)` is a shared per-installation kill switch;
`into_inner()` removes the wrapper. No process-wide hook is installed.

Commands use explicit typed registration, never a source evaluator:

```rust
# #[cfg(feature = "diagnostics")]
# fn command() -> Result<(), nancyrx::ConfigurationError> {
use nancyrx::{DiagnosticCommand, DiagnosticError};
let command = DiagnosticCommand::new("echo", "Echo a typed number",
    |value: u32, _| async move { Ok::<_, DiagnosticError>(value) })?;
# Ok(()) }
```

Add argument descriptions with `argument`; deserialization enforces the Rust
argument type. Register with `Diagnostics::command`. Command discovery and
execution require operator authentication, and execution requires CSRF. Unknown
commands return 404, bad arguments 400 and provider failures a generic 500.
Callbacks can perform privileged work: register only intended operations. The
request deadline bounds async work but cannot stop arbitrary blocking user code.

There are at most 64 commands, 16 described arguments per command and 64 KiB of
serialized output. Credential-like JSON field names are recursively redacted;
providers must still avoid secrets in free text or innocently named fields.
`view` selects an explicitly registered native MiniJinja template for the
redacted result. The dashboard uses native HTML templates, not Nancy's old JS or
SSVE grammar. Tests cover session expiry/replay, CSRF, validation, template use,
redaction, bounded output and failed providers.
