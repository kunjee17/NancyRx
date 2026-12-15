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
