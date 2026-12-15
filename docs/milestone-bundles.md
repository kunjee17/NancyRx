# Milestones 5–8 implementation batches

The milestone bundle workflow replaces one branch per issue for this work,
as requested. Each milestone has its own branch and PR. Keep the original issues
and their acceptance tests/parity rows; close them only after the bundle passes
local verification and every GitHub check, merges, and its branch is cleaned.

1. Milestone 5, #34–40: response helpers, serializer registry, negotiation and
   processors, per-route controls, extension/coercion conventions, streaming and
   files, caching and opt-in JSONP. Branch: feat/milestone-5-responses.
2. Milestone 6, #41–50: view contracts/discovery/caching, SSVE and the shipped
   template engine families, with explicit Rust adapters and migration tests.
3. Milestone 7, #51–55: safe resource paths, static/embedded assets, culture and
   localization. Build on the response and view contracts.
4. Milestone 8, #56–64: principals/authorization, cookies, cryptography/key
   management, sessions/CSRF, authentication and HTTPS guards.

Use the pinned Nancy v2.0.0 implementation and fixtures to resolve inherited
behavior. Do not mark adapter stubs as parity or drop acceptance cases to make a
milestone appear complete. Preserve Nancy::new and optional nancy! syntax.

Development commands run one at a time through just, with one build worker and
one test thread by default. CI jobs can run independently. Required checks remain
formatting of all Cargo scope, parity, core/macros builds, Clippy with warnings
denied, nextest, doctests and measured CRAP at threshold 30.
