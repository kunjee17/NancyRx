# Identity and security

`Nancy::new` and the optional DSL use the same security contracts. Nothing installs
an authenticator, session cookie or CSRF token implicitly. Compose protected and
public modules explicitly:

```rust
use nancyrx::{Authentication, Authorization, ClaimRequirement, Context, Nancy, Principal};

let bearer = Authentication::stateless(|ctx| async move {
    // Replace this demonstration check with an application token verifier.
    Ok(ctx.header("authorization")
        .filter(|value| *value == "Bearer example")
        .map(|_| Principal::authenticated("alice").claim("role", "reader")))
});
let api = Nancy::new("/api")
    .authentication(bearer)
    .authorize(Authorization::all_claims([ClaimRequirement::is("role", "reader")]))
    .get("/", |ctx: &Context| ctx.user().subject().unwrap().to_owned());
let app = Nancy::new("/").get("/", || "Hello").include(api);
```

`Principal` holds multiple `Identity` values. The primary identity determines
authentication, as in Nancy 2; claim predicates search all identities. Missing
authentication yields 401; failed claims or a predicate yield 403. Empty all-claim
requirements succeed for an authenticated user; empty any-claim requirements
fail. `with_domain`/`domain::<T>` attach application data without string casts.
Debug output omits subjects, claim values and attached domain data.

Module settings apply to existing and future routes owned by that module.
`authorize_route` and `require_https_route` target an already declared route by
method and full module-relative template; missing or ambiguous targets are
configuration errors. Included modules keep their own policies. A subsequent
change to the same module setting replaces its route-specific counterpart;
changes to other settings preserve it. Use `Authorization::anonymous()` for a
public route in an otherwise protected module.

## Authentication and ordering

`global_authentication` resolves identities on dynamic requests before global
Before hooks. `authentication` resolves identities in the selected module before
its Before hooks and handler. Resolution tries configured authenticators in order;
the first authenticated principal wins, including a principal supplied by trusted
upstream middleware. Providers returning no principal leave the request anonymous.
Callback errors/panics produce the generic `authentication_unavailable` error;
credential contents do not become framework error messages. Async callbacks share
the request deadline and cancellation. Request-specific data is never cached in an
application authenticator.

`BasicAuthentication::new(realm, validator)?.authentication()` accepts a synchronous
credential validator returning an optional principal. Parsing requires one complete
Basic scheme/token pair, canonical Base64 and UTF-8. The first colon separates the
username from the password; additional password colons survive. Invalid/missing
credentials remain anonymous. Realm quotes and backslashes are escaped. Prompts
are `Always`, `Never`, or `NonAjax` (default); Ajax means
`X-Requested-With: XMLHttpRequest`. Installing authentication does not itself
require authentication: add `requires_authentication` or a claims policy. This
explicit split retains Nancy's application/module roles without implicit guards.

Module transport checks run before authentication, then CSRF and authorization,
then module Before hooks and the handler. Dependency factories initialize first.
Global Before hooks run before selection of module guards; place application-wide
transport requirements in `global_https`, which also runs before static resources.
Module After hooks can observe guard responses. A module authenticator owns its
challenge policy and suppresses the global challenge, so a Basic API module can
coexist with Forms UI authentication without login redirects.

The runnable `security` example uses an application-owned bearer resolver. A real
Tower authentication layer can instead insert a `Principal` into request
extensions; the framework does not define a token package or validate arbitrary
bearer token formats.

## Cookies

`ctx.cookies()` parses once per request; `ctx.cookie(name)` returns an owned optional
value. Cookie values use the existing cookie crate's percent encoding. Duplicate
names, invalid/control values and malformed cookies fail closed. Limits are 16 KiB
of request cookie headers and 64 cookies. Debug output reports only their count.

`CookieSettings` configures name, domain, path, Secure, HttpOnly, SameSite,
Partitioned and absolute Unix-second expiration. `header(value, lifetime)` returns
a checked header; lifetime supplies Max-Age, which takes browser precedence over
Expires. `ctx.set_cookie` queues independent Set-Cookie headers; `delete_cookie`
uses the same scope with Max-Age=0. `response(body).cookie(...)` constructs an
explicit response cookie. Raw attribute strings are validated before passing them
to the native serializer, preventing silent truncation and header injection.
Headers are limited to 4096 bytes, values to 3800 bytes and queued writes to 32.

Secure and HttpOnly default true, SameSite defaults Lax. SameSite=None and
Partitioned require Secure. `__Host-` and `__Secure-` prefix rules are checked.
Use an explicit `secure = false` only for an HTTP development setup. The in-memory
Browser passes cookies explicitly; it does not simulate a browser cookie jar or
browser attribute enforcement.

## Protection and shared keys

Create a `KeyRing` with explicitly provided `KeyMaterial`, then construct
`Cryptography`. `SystemKeyGenerator` generates 64 random bytes: independent 32-byte
AES-256-GCM and HMAC-SHA-256 key material. Persist keys in the host's secret store;
do not generate a different ring on each restart or instance. `KeyProvider`
adapts a host-managed active key and retained lookup keys, replacing the role of
.NET MachineKey. `KeyGenerator`, `EncryptionProvider` and
`AuthenticationCodeProvider` are replaceable contracts. HMAC verification uses
ring's constant-time verifier. The standalone `NoEncryption` provider is rejected
for protected cookies and values.

Protection uses ring AES-256-GCM with a fresh random 96-bit nonce and 128-bit tag.
The authenticated data binds the format version, key ID and purpose. Keep key IDs
stable, select a new active key to rotate, and retain old keys for at least the
longest outstanding cookie/token lifetime. Removing a key invalidates its tickets.
The host owns cluster-wide key usage and retirement: rotate well before 2^32
encryptions per key across all instances; do not share the key with other nonce
allocators. Key rings accept at most 32 keys. There is no automatic persistence,
key derivation from passwords, or silent ephemeral production key.

The versioned URL-safe Base64 frame is an encoding of authenticated ciphertext;
it is not Nancy/.NET wire compatible. Public `protect`/`unprotect` purposes occupy
a separate namespace from framework cookies. Plaintext is bounded to 16 KiB and
encoded input to 32 KiB. Authentication deliberately collapses unknown key,
truncation, invalid encoding and failed unprotection into an anonymous user;
failures while issuing values or resolving
identities produce a generic error. Keys and native expanded
key objects have no secret-bearing Debug implementation. `KeyBytes` zeroizes its
owned bytes on drop; `expose()` is an explicit opt-in to access them. Application
copies and native provider key schedules follow their own lifetimes.

## Sessions and CSRF

`Sessions::cookie(crypto)` enables per-request JSON sessions; pass it to
`Nancy::sessions`. Configure the public cookie settings and lifetime before
registration. `SessionSerializer` supplies a custom codec. `ctx.session()` exposes
typed `get`, `insert`, `remove`, `clear`, `len`, and `has_changed`. Disabled session
data operations return an error. Untouched sessions emit no cookie; clearing
deletes the cookie. Serialized data is limited to 1800 bytes and 64 keys; failed
mutations leave the previous session intact. Invalid, expired or wrong-key cookies
recover as empty sessions and queue deletion. Instances with shared keys can read
each other's cookies. The `CurrentCulture` entry feeds culture selection before
static/view discovery. Cookie session state is client-side: concurrent updates to
the same cookie have last-response-wins behavior, and old cookies remain replayable
until expiry/key retirement. Use server-side application state for revocation.

Register `Csrf::new(crypto)` with `Nancy::csrf`; enable module guards with
`Nancy::validate_csrf`. `ctx.csrf_token()` issues a fresh submission token bound to
a protected random client cookie and current identity. `ctx.anti_forgery()` returns
a hidden input. MiniJinja `anti_forgery()` uses the same provider; an explicitly
registered `AntiForgeryToken` application view helper takes precedence. Compiled
view programs never retain request tokens. Askama/custom engines call the context
helper directly. Original SSVE syntax remains the separate compatibility backlog.

Submit `csrf_token` in URL-encoded/multipart forms or `X-CSRF-Token`. Duplicate
values and conflicting form/header values are rejected. Default safe methods are
GET, HEAD and OPTIONS; configure `safe_methods` explicitly if needed. Lifetime,
field/header names and an additional application validator are configurable.
The custom validator runs after cryptographic/client/identity validation; it
cannot turn a tampered token into a valid one. Tokens are reusable until expiry;
they are not one-time replay tokens. Fetch a new token after identity changes.
Session storage is optional because the protected client cookie supplies binding.

## Forms authentication

`FormsAuthentication::new(crypto, "/login", async_user_lookup)` maps a protected
user identifier to a current principal. Pass `.authentication()?` to application
or module authentication. The application validates credentials itself, then calls
`ctx.login(user_id, remember_seconds, target).await`; logout uses
`ctx.logout(target).await`. Both require an unsafe method and a valid CSRF token.
The helpers never accept credentials as proof of identity themselves.

`None` for remember creates a browser-session cookie with the configured server
ticket lifetime. `Some(seconds)` sets Max-Age and the ticket expiry. Missing/invalid
cookies and unknown users stay anonymous; lookup errors produce a generic 500.
Targets must be local absolute paths inside the configured application base;
external, encoded network-path, backslash, dot-segment and control redirects are
rejected before cookie writes. `None` for target returns 200. Ajax helpers return
200 even when given a target. A normal protected UI 401 redirects to the configured
login page with an encoded returnUrl; `redirect = false` retains 401 behavior.
Logout deletes the browser cookie. Immediate revocation of a copied old ticket
requires the application's lookup/revocation store; it is not implied by deletion.

## HTTPS and cache boundaries

`Https::redirect("example.test:8443")` uses a configured validated canonical
authority, preserves the original request path/query and prevents Host-header open
redirects. Nancy's GET-only 302 redirect behavior is retained; other insecure
methods are rejected with 403. `Https::reject()` always rejects insecure requests.
Use application, module or route guards as needed. Only trusted
`TransportSecurity::Tls` metadata satisfies a guard. URI schemes and forwarded
headers do not prove TLS. `Browser::secure()` simulates verified TLS for tests;
Native TLS and trusted-proxy adapters are described in [hosting and deployment](hosting.md).

Authenticated, session-accessing, token-rendering and cookie-writing responses use
no-store, drop validators and bypass conditional 304 helpers and JSONP. Public
static caching remains available. Cookie/session mutations are committed after
normal processing; server-error responses discard queued writes. Application
handlers should read private state before invoking conditional cache helpers.
