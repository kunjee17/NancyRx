# Routing

`Nancy::new("/api").get("/users", handler)` registers `GET /api/users`.
The same low-ceremony API offers `post`, `put`, `patch`, `delete`, `head` and
`options`. `route(Method, path, handler)` accepts an arbitrary HTTP method.
The optional macro uses the same verb names:

```rust,ignore
nancy! { "/api" {
    get "/users" => "users";
    post "/users" => StatusCode::CREATED;
} }
```

Registration is keyed by method and fully prefixed path. The same path can have
different methods in independent modules. Hooks, state factories and route
metadata retain their declaring module's scope. Duplicate method/path pairs and
conflicting capture patterns under the same method fail at construction.

Matching uses the path without its query. An unknown path returns 404; a path
with routes under other methods returns 405 and a sorted, deduplicated `Allow`
header. Each method has an independent matcher, so a literal route under POST
cannot hide a GET capture. HEAD and OPTIONS behavior is described below.

The original hello-world example stays unchanged. Nancy 2 defaults use
case-insensitive literals and remove empty segments. See
[routing configuration](routing-configuration.md) for strict matching, application
bases, custom resolution and immutable cache snapshots.

## Named captures and URL round trips

`/users/{user}/posts/{post}` requires nonempty segments. Raw URI segments are UTF-8
decoded exactly once before matching; `+` stays a plus in paths.
`ctx.params["user"]` offers the minimal syntax, while `get` and `parse::<T>`
provide fallible access. `ctx.path()` retains the original encoded path and
`ctx.route.pattern` retains the template for diagnostics without substituting data.

`/files/a%2Fb` matches `/files/{name}` with `name = "a/b"`; it does not become
`/files/a/b`. `%252F` becomes the literal text `%2F`. Malformed escapes and
invalid UTF-8 in captures produce 400 before hooks/state/handlers. An empty
required segment produces 404. Query separators do not participate in path routing.

This is a deliberate Rust safety contract: Nancy 2's resolver decodes the entire
path before trie matching, whereas NancyRx retains encoded separators as data.
Use `Url::route` with raw values to build reversible URLs. `tests/captures.rs`
checks this property across generated Unicode and reserved-character combinations,
plus empty-segment and malformed-encoding cases.

## Optional captures and defaults

`/users/{name?}` matches `/users` with an absent `name`, or `/users/Nancy`
with a provided value. `/pages/{page?1}` supplies the literal default `1` when
omitted. Defaults are template text, not percent-decoded URL data. A provided
value overrides the default and is decoded once. `/api/{lang?en}/users/{id}`
supports the optional segment in the middle, including a following required capture.
The builder and macro use the same grammar.

With strict routing, an empty segment is distinct from omission: `/users/`
is not `/users`. The default Nancy 2 normalization removes empty segments, so
both paths select an omitted optional value. Optional captures must occupy a whole segment; names
use ASCII letters, digits or underscore. Duplicate capture names, malformed braces,
queries outside captures, multiple `?` markers, and ambiguous expanded routes fail
at startup. Adjacent optional captures that yield the same shape are ambiguous.
At most eight optional segments are accepted (256 startup variants). This explicit
resource bound is a Rust difference from Nancy's trie implementation. Route
inventory and resolved metadata retain the original optional template once.

## Greedy captures

`/files/{path*}` captures one or more nonempty segments. `/files/a/b` yields
`a/b`; `/files` and `/files/` do not supply a capture. The middle form
`/files/{path*}/download` matches the suffix and retains the longest matching
capture. Encoded separators and Unicode still decode once after path matching.
Literal routes and ordinary captures win over a broader greedy alternative.
Greedy captures occupy a whole segment; multiple greedy captures in one template
are rejected as ambiguous.

These routes use startup-compiled Rust regex automata, replacing the prototype's
radix router because middle greedy captures cannot be represented there. The
application keeps an immutable ordered route list shared by clones. Templates
are limited to 8192 bytes, compiled patterns/cache to 1 MiB each, nesting to 64,
and request paths to 16384 bytes (414 above that). Matching currently scans the
registered routes; this is a functional routing baseline, not a throughput claim.
Nancy has no equivalent declared resource limits; they are explicit Rust bounds.

## Regex and composite segments

`/regex/(?<foo>\d{2,4})/{bar}` supports named regex captures, matching the Nancy 2
fixture in `DefaultRouteResolverFixture`. Noncapturing forms such as `(?:cat|dog)`
also work. Each segment expression matches its entire segment. Unlike Nancy's
unanchored `RegExNode`, incidental substrings do not match. Expressions operate
on decoded UTF-8 segments; a decoded slash stays inside its original segment.
The original encoded URI remains available on context.

`/files/{file}.{extension}` combines literals and captures, allowing empty
composite parts as Nancy does. Captures are greedy within the segment, so
`archive.tar.gz` yields `archive.tar` and `gz`. Whole-path expressions use the
Nancy form `/^(?:(?<name>[a-z]+)/(?<action>[a-z]+))$`; this consumes the remaining
path after its preceding slash, can follow a module prefix, and must come last.
Optional segments can precede ordinary regex segments.

The Rust `regex` dialect supports named/noncapturing groups and Unicode classes,
but rejects .NET look-around and backreferences. Invalid/unsupported expressions
fail at construction with a dialect diagnostic. Compilation retains the 1 MiB
pattern/cache and depth-64 bounds, plus a 128-segment template limit. The path
limit is 16384 encoded bytes. The engine avoids backtracking; adversarial nested
repetition and long-input cases are integration-tested without timing assertions.

## Scoring and conditions

Candidates sort by matched template segment count, then summed Nancy 2 scores:
literal 10000, constrained capture 2000, ordinary/optional/regex capture 1000,
composite/whole-path regex 100, greedy capture 0. Optional variants use their
expanded segment count. The pinned `MatchResult.CompareTo` then favors the later
declaration within a module. NancyRx follows that 2.x source behavior, despite the
older wiki's first-declaration wording. Equal-score modules use their first explicit
registration order; this makes Nancy's unspecified assembly-loading tie deterministic.

`.get_when("/{id}", |ctx| ctx.header("x-choice") == Some("yes"), handler)`
adds a condition; `route_when` accepts any method. The macro form is
`get "/{id}" when |ctx| condition => response;` (or `=> |ctx| response;`).
Conditions return `bool` or `Result<bool, E>`. They see the candidate's decoded
parameters, metadata and upstream extensions, before module state factories/hooks.
False skips the candidate; all-false candidates yield 404. An explicit condition
error returns an empty 500 without exposing its value. Rust panics are programmer
errors and are not converted into condition results.

Only the selected candidate runs factories, hooks and handler. Equivalent shapes
require a condition on at least one declaration; unconditional duplicates remain
startup errors. `route_ambiguities()` reports equal-score/equivalent-shape conditional
ties without evaluating callbacks. It is a structural diagnostic, not an exhaustive
proof of arbitrary regex or custom-constraint overlap.

## HEAD, OPTIONS and method errors

By default HEAD resolves through GET, including its predicate and module pipeline;
`ctx.method()` remains HEAD and resolved route metadata identifies GET. Explicit
HEAD declarations are used only after `.explicit_head_routing(true)`, which also
disables fallback to GET. Every HEAD result, including errors, suppresses its body.
Existing content length is preserved; otherwise buffered representation length is
computed before suppression, except for statuses that forbid it. Transfer encoding
is removed. Native HTTP and Browser tests cover this contract.

An explicit OPTIONS handler takes precedence. Otherwise OPTIONS returns empty 200
with Allow, even for an unknown path (empty Allow), matching Nancy 2's resolver.
Allow lists registered matching methods, sorted and deduplicated across modules;
it does not invent implicit HEAD or OPTIONS entries. Like Nancy's trie GetOptions,
advertisement reflects path/constraint matches without evaluating route predicates.
`.disable_method_not_allowed_responses(true)` changes unmatched non-OPTIONS methods
from 405 to 404 without an Allow header. These options apply to the whole application.
