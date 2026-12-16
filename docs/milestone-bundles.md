# Milestones 5–10 implementation batches

The milestone bundle workflow replaces one branch per issue for this work,
as requested. Each milestone has its own branch and PR. Keep the original issues
and their acceptance tests/parity rows; close them only after the bundle passes
local verification and every GitHub check, merges, and its branch is cleaned.

1. Milestone 5, #34–40: response helpers, serializer registry, negotiation and
   processors, per-route controls, extension/coercion conventions, streaming and
   files, caching and opt-in JSONP. Branch: feat/milestone-5-responses.
2. Milestone 6, #41–44 and #50: shared view contracts/discovery/caching,
   MiniJinja runtime views and Askama compile-time integration. #45–49 remain
   open in milestone 11 as optional adapter follow-ups.
3. Milestone 7, #51–55: safe resource paths, static/embedded assets, culture and
   localization. Build on the response and view contracts.
4. Milestone 8, #56–64: principals/authorization, cookies, cryptography/key
   management, sessions/CSRF, authentication and HTTPS guards.

5. Milestone 9, #65–71: host lifecycle/conformance, Tower pass-through, TLS,
   trusted proxies, tracked upgrades and tested container/service deployment.

Use the pinned Nancy v2.0.0 implementation and fixtures to resolve inherited
behavior. Do not mark adapter stubs as parity or drop acceptance cases to make a
milestone appear complete. Preserve Nancy::new and optional nancy! syntax.

Development commands run one at a time through just, with one build worker and
one test thread by default. CI jobs can run independently. Required checks remain
formatting of all Cargo scope, parity, core/macros builds, Clippy with warnings
denied, nextest, doctests and measured CRAP at threshold 30.

## Template engine decision

The user chose existing template engines to avoid maintaining a custom SSVE
parser. MiniJinja is the default runtime backend; Askama provides the optional
compile-time role. Preserve Nancy's view API/composition capabilities and test
migrated rendered outputs. Original SSVE syntax is a separate compatibility
backlog, not claimed as implemented by the runtime backend. Remove the draft
custom parser. Other shipped adapter roles should reuse existing libraries.

The user confirmed MiniJinja plus Askama first. Other adapters may be retained
when fully implemented and verified; the current drafts had not completed that
bar, so they are removed from this bundle. Milestone 11 retains #45–49 and the
requested Tera integration. No optional engine is falsely marked complete.


6. Milestone 10, #72–78: bounded tracing, isolated optional diagnostics and typed
   commands, richer opt-in Browser flows, pinned corpus/properties/native fuzzing,
   NancyFX 2.x concept migration guide, actual package consumers and release audit.
   Branch: feat/milestone-10-release. Complete verification, PR, merge and cleanup,
   then hold. Publication and milestone 11 are outside this batch.
