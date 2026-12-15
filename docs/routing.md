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
cannot hide a GET capture. Automatic HEAD fallback and OPTIONS are tracked
separately; this increment supports explicitly registered methods.

The original hello-world example stays unchanged. At this stage matching is
case-sensitive, and trailing/repeated slashes are significant; configuration
and Nancy's default normalization are addressed by the route-configuration issue.

## Named captures and URL round trips

`/users/{user}/posts/{post}` requires nonempty segments. Captures are UTF-8
decoded exactly once after matching the encoded path; `+` stays a plus in paths.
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

An empty segment is distinct from omission: `/users/` is not `/users` under the
current strict slash policy. Optional captures must occupy a whole segment; names
use ASCII letters, digits or underscore. Duplicate capture names, malformed braces,
queries outside captures, multiple `?` markers, and ambiguous expanded routes fail
at startup. Adjacent optional captures that yield the same shape are ambiguous.
At most eight optional segments are accepted (256 startup variants). This explicit
resource bound is a Rust difference from Nancy's trie implementation. Route
inventory and resolved metadata retain the original optional template once.
