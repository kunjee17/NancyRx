# Supported-core release checkpoint

Version 0.1.0 is a supported-core candidate. Milestones 1–10 cover the core
application, routing, binding, composition, responses, native views, resources,
localization, security, hosting, diagnostics and testing contracts. It is not a
claim of complete Nancy package or template-language compatibility.

The [release scope](reference/release-scope.json) is machine checked against all
77 feature contracts and 37 pinned reference projects. The five optional engine
roles (#45–49) remain in milestone 11 under the earlier MiniJinja/Askama decision.
Original SSVE grammar (#116) and the additional Tera integration (#117) remain
follow-ups. Retained capability adaptations are recorded in the parity inventory;
those adapters are not silently counted as implemented. Removed pre-2.x APIs,
CLR binary compatibility/assembly scanning and WASM are outside this checkpoint.

## Version, compiler and crate policy

The project is one library crate. The builder is always available. `macros`,
`tls`, `websockets`, `tracing`, `diagnostics` and `testing` are independent opt-in
features. Default features are empty. `testing` adds the stateful in-memory
client and HTML/model observations; production request metadata is not reflected
into wire headers by those helpers. Diagnostics requires explicit installation,
enabling, credentials and trust configuration even when its feature is compiled.

The minimum supported compiler is Rust 1.98. Stable CI checks all targets in core
and all-feature configurations; a separate 1.98 job checks all-feature library
compatibility. Nightly is used only by the sanitizer fuzz harness. The currently
validated release target is Linux x86_64. Other targets need their own checks
before an application claims support for them.

While APIs are below 1.0, intentional public API/behavior changes and compiler
minimum increases require a minor version change and documented migration notes.
Compatible bug fixes use patch releases. Cryptographic framing, cookie purposes
and persisted data changes require explicit compatibility/rotation notes and
regressions. Cargo.lock pins the reviewed application/test dependency set.

## Distribution and attribution

NancyRx uses MIT terms, with Nancy's original copyright and reference provenance
retained in NOTICE. Third-party dependencies retain their own licenses.
`target/release-audit.json` records dependency license metadata and the tested
artifact hash. Library packages contain the public sources, docs, examples and
license notices; local credentials, tool state, test fixtures, caches and build
outputs are excluded. Binary/image distributors must retain applicable dependency
notices alongside their distribution.

Publication remains disabled (`publish = false`). Completing this checkpoint
prepares and verifies a source artifact; it does not publish a crate, create a
public release/tag or start milestone 11. Those are separate maintainer actions.

## Reproducible verification

Install the stable compiler, just, nextest, cargo-llvm-cov and cargo-crap as used
by CI. The fixture scripts use Python 3.12 or newer. Development defaults to one
compiler worker and one test thread; commands run in sequence.

```sh
just verify
just fuzz-smoke
just docker-smoke
```

`verify` checks formatting of every Cargo scope, the parity inventory, core and
all-feature builds/lints/tests/doctests, source-free view/host fixtures, a packaged
consumer and the release-scope audit, followed by fresh coverage and CRAP at 30.
No production scope is excluded to improve that score.

`just release-check` packages the current checkout, validates its file allowlist,
then builds a clean downstream application plus a separate validator/module
extension against the extracted artifact. It runs core and full configurations
without their source directories. API negotiation/validation, Forms UI/CSRF/
sessions and native HTTP are exercised. The report includes a digest of the
packaged sources so the scope audit rejects stale evidence after source changes.

Review builds may package a dirty checkout with Cargo's explicit `--allow-dirty`;
the report records that state. Release/tag builds must start from a clean commit.
CI requires all current-head jobs to pass before merge. A failing gate is fixed,
not bypassed or excluded.

See [robustness testing](robustness.md) for the bounded seeded ASan run, property
regressions and longer fuzz campaigns. Passing those checks is evidence for the
covered contracts and bounds, not a guarantee for every application or input.
