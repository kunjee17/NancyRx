# Hosting and deployment

`Nancy` remains a Tower service. `Host` supplies the HTTP/1 transport; embedding
applications own their runtime and shutdown policy. The library installs no
process signal handlers. The [console example](../examples/hosted_app.rs) handles
SIGTERM/SIGINT before announcing readiness.

```rust,no_run
use nancyrx::{Host, Nancy};
# async fn example() -> std::io::Result<()> {
let host = Host::new().start("0.0.0.0:3000", Nancy::new("/").get("/", || "Hello!")) .await?;
let address = host.address(); // Bound and ready, including ephemeral ports.
let report = host.shutdown().await?;
# Ok(()) }
```

For an existing listener use `Host::serve_until(listener, app, shutdown_future)`.
Configure `max_connections`, `drain_timeout` and `on_error` before starting.
Defaults are 1,024 connections and a 30 second drain. Shutdown closes the listener,
finishes active HTTP responses and signals upgraded protocols. The deadline
aborts remaining tasks. Upgrades retain their connection permit until completion.
`HostReport.accepted` counts TCP connections, `completed` counts finished HTTP and
upgrade tasks, and `aborted` counts unfinished tasks at the deadline. Dropping a
`RunningHost` signals shutdown; await `shutdown()` when completion matters.
Error callbacks receive categories without request bodies or credentials.

## Adapter contract

Requests retain the original HTTP version, URI and raw query. Routing decodes
path captures through the shared URL policy, preserving encoded separators and
rejecting invalid encoding. Application base paths are configured explicitly;
proxies must preserve them. `ConnectionInfo` supplies the actual socket peer and
local address. Hosts insert trusted `TransportSecurity`; headers alone cannot
assert TLS. Other middleware can attach typed request extensions.

Incoming bodies are owned, nonseekable streams and read within the application
transport limit. Responses preserve status, separate Set-Cookie fields and body
stream ownership. HEAD suppresses body bytes while preserving response metadata.
Disconnect drops the streaming response and cancels its request control.
[The conformance suite](../tests/host_conformance.rs) runs the same scenarios
against Browser and actual Hyper connections.

`nancy.pass_through(fallback)` hands 404 responses to an outer Tower service.
Use `.statuses([...])` or `.when(|request, response| ...)` to change the decision.
The fallback receives the original request parts and a bounded `Bytes` body,
read once. Tentative response bodies, headers, cookies and upgrades are discarded;
application side effects cannot be rolled back. Body read failures are terminal.
The fallback's readiness and error type are preserved.

## TLS and client certificates

Enable `tls` for maintained Tokio Rustls transport with the AWS-LC provider.
`Tls::from_der(chain, key, ClientAuthentication::Disabled)` accepts owned DER
material. `Optional(roots)` and `Required(roots)` verify client chains against
explicit trust roots; optional authentication still rejects invalid certificates.
Only verified native credentials populate `ClientCertificates` in the context.
Applications can map an allowed leaf certificate to a principal through
`Authentication::stateless`; transport trust alone does not grant authorization.
See [TLS tests](../tests/tls.rs) for runnable certificate fixtures and policy hooks.
For custom Rustls verifiers/configuration use `Tls::from_config`; the reexported
`rustls` module ensures matching types. ALPN is HTTP/1.1 for this host.

`Host::tls(config.clone())` enables TLS, with a default ten second handshake
limit, configurable through `handshake_timeout`. Failed handshakes never enter
the application. `config.reload(replacement)` atomically changes subsequent
handshakes; existing connections retain their session. Load and validate a full
replacement before publishing it. Reload is explicit, without a file watcher or
OS certificate store dependency.

## Reverse proxies

`TrustedProxies::new(["10.42.0.2/32"])` accepts exact IPs or CIDRs. Apply it with
`Nancy::trusted_proxies`. Only a verified direct peer in those networks may supply
forwarding metadata. `Forwarded` takes precedence over X-Forwarded-For/Proto/Host;
a malformed preferred family fails with 400. The trust walk proceeds right to
left and stops at the first untrusted client. Quoted IPv6 is supported. Unknown
or obfuscated addresses, duplicate fields and ambiguous cardinality are rejected.
Headers are bounded to 8 KiB per family and 16 hops by default (configurable to 64).

`ctx.client_ip()`, `ctx.external_request()` and `ctx.external_url("~/path")` use
verified metadata; the original socket peer remains available. HTTPS guards use
the verified external scheme. Cookie Secure remains an explicit policy and is
on by default. Do not trust every address or reflect arbitrary Host values into
public URLs. The included Nginx recipe overwrites forwarding headers and sets a
configured canonical authority. `X-Forwarded-Prefix` is not used: configure the
same base on the app and proxy and preserve the request path.

## Protocol upgrades

Enable `websockets` for `ctx.websocket(WebSocketOptions::default(), callback)`.
Tungstenite validates handshakes and frames; Nancy keeps routing, authentication,
CSRF/authorization and final-response selection ahead of ownership transfer.
Defaults limit messages to 1 MiB and frames to 64 KiB. Browser Origin must match
the verified public origin unless explicitly allowed; clients without Origin
are accepted. Configure subprotocols and limits explicitly when needed.

Callbacks receive a host shutdown token and must close or finish when signalled.
The host tracks their lifetime and aborts after its drain deadline. An After hook
or pass-through decision that replaces a 101 response prevents the callback.
Browser has no network upgrade capability and returns 501. Generic HTTP/1.1
protocol integrations may use `ctx.upgrade(response_101, callback)`.

## Container and service recipe

The [hosted application](../examples/support/hosted_app.rs) embeds templates and
assets and demonstrates bearer authentication, CSRF and encrypted cookie sessions
under `/app`. It starts without a source tree. Set these required secrets through
your deployment secret manager or environment file with restricted permissions:

- `NANCY_SECURITY_KEY`: 64 random bytes, URL-safe Base64 without padding. Keep the
  same key on all replicas and across restarts to preserve encrypted sessions.
- `NANCY_BEARER_TOKEN`: a random token of at least 32 bytes. This example uses a
  single deployment credential; replace its identity provider for a real app.

Optional settings: `NANCY_BIND` (default `0.0.0.0:3000`), `NANCY_BASE`,
`NANCY_TRUSTED_PROXIES`, `NANCY_CONNECTION_LIMIT` (1024),
`NANCY_DRAIN_SECONDS` (30). `NANCY_ALLOW_HTTP=1` explicitly enables local plain
HTTP and non-Secure example cookies; production defaults require verified HTTPS
for the protected API. Missing or invalid configuration fails before listening.

```sh
cargo build --locked --release --all-features --example hosted_app
# Set required secrets first; for local HTTP only:
NANCY_ALLOW_HTTP=1 NANCY_BASE=/app target/release/examples/hosted_app
```

For TLS termination, set `NANCY_PUBLIC_AUTHORITY` (for example `example.com`),
`NANCY_CERTIFICATE_FILE` and `NANCY_PRIVATE_KEY_FILE` to absolute PEM paths, plus
the required secrets. Then run:

```sh
docker compose -f deploy/compose.yaml up -d --build
docker compose -f deploy/compose.yaml stop
```

The example publishes TLS on localhost:8443 by default. Set
`NANCY_PUBLISH_HOST=0.0.0.0` and `NANCY_HTTPS_PORT=443` for public access after
configuring DNS/certificates. Its private subnet and fixed app/proxy addresses
are configurable (`NANCY_SUBNET`, `NANCY_APP_IP`, `NANCY_PROXY_IP`); trust only the
proxy address. Keep the app port private. The runtime runs as UID/GID 10001 with
read-only filesystem, no capabilities, embedded assets and an exec entrypoint.
Compose allows 35 seconds to stop, exceeding the application's default drain.

For a Linux service, install the release binary as `/opt/nancyrx/nancyrx-host`,
create a `nancyrx` service account, write `/etc/nancyrx/environment`, and install
[deploy/nancyrx.service](../deploy/nancyrx.service). Bind to loopback behind your
proxy and configure its exact trusted peer. Use `systemctl enable --now nancyrx`
after installation. The service forwards SIGTERM with the same drain allowance.

`just host-smoke` builds and tests the source-free CLI. `just docker-smoke` builds
the actual image and tests TLS Nginx forwarding, subpaths, views/assets, secure
sessions across restart, WebSocket upgrade, runtime user and shutdown. It needs
Docker Compose and OpenSSL and removes its own isolated test resources.

Nancy.Hosting.Self maps to `Host`; Aspnet hosting responsibilities map to the
Tower/Hyper request-response contract; OWIN environment and pass-through map to
typed extensions and `PassThrough`. Deployment uses native Rust processes rather
than CLR/IIS binary compatibility. HTTP/2 and HTTP/3 are not advertised by this
HTTP/1 host; another Tower adapter may provide them.
