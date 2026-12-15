# Views and existing template engines

NancyRx owns view selection, model/context handoff, source registration and
application composition. MiniJinja owns parsing, escaping, template inheritance,
includes, expressions and filters. We do not maintain an SSVE interpreter.

```rust
use nancyrx::{Browser, Context, Nancy, Views};
use serde::Serialize;

#[derive(Serialize)]
struct GreetingModel { name: String }

# async fn example() -> Result<(), Box<dyn std::error::Error>> {
let views = Views::new()
    .template("Greeting.html", "<h1>Hello {{ Model.name }}!</h1>")?;
let app = Nancy::new("/")
    .views(views)
    .get("/", |ctx: &Context| ctx.view_model(GreetingModel { name: "Nancy".into() }));
Browser::new(app).get("/").send().await?.assert_body("<h1>Hello Nancy!</h1>");
# Ok(()) }
```

Use `ctx.view("Greeting", model)` for an explicit name. A typed model named
`GreetingModel` infers `Greeting`; JSON values need an explicit name. Negotiation
uses the same renderer: `negotiate(model).view("Greeting")` participates in
`Accept: text/html`. Without a matching inferred view, JSON negotiation remains
available. An explicitly requested missing or ambiguous view is a rendering
error, with an empty HTTP error body by default.

Register `EmbeddedViews(&[("Greeting.html", include_str!("..."))])` or a
`DirectoryViews::new("templates")` provider with `Views::provider`. Directory
providers snapshot recognized UTF-8 sources at registration, reject symlinks,
and bound file count, bytes and traversal depth. They retain no request models.
Development `ViewConfiguration.runtime_updates` refreshes known sources;
`runtime_discovery` adds new sources. Production defaults disable both. Updating
one cloned application leaves the other's source registry unchanged.

Lookup tries module path/name locations, then `views/` (also `Views/`) and root.
At each location an exact culture suffix such as `-fr-CA`, then `-fr`, precedes
the unsuffixed fallback. Configured `RequestCulture` supplies the culture hook; `ValidationLocale`
remains the standalone fallback. See [localization](localization.md).
Multiple extensions at the same priority are an error; use an explicit extension
to resolve the ambiguity. Logical paths reject traversal and host path syntax.

Templates receive `Model`, flattened model object properties, `ViewBag`,
`Context.Request.Path`, `Context.Request.Method` and `Context.Culture`. Headers,
environment variables and arbitrary host state are not implicitly exposed.
Compiled template caches contain source/program data only. Each render receives
fresh models, request context and helper closures.

## Composition and migration

Use native MiniJinja composition:

```jinja
{% extends 'Layout.html' %}
{% block title %}People{% endblock %}
{% block body %}
  {% for person in Model.people %}
    {% with Model=person %}{% include 'Person.html' %}{% endwith %}
  {% endfor %}
{% endblock %}
```

SSVE `@Model.Name` becomes `{{ Model.Name }}`, loops become `for` blocks, boolean
conditions become `if`, master/section declarations become inheritance/blocks,
and partials become includes. This migrates the capability, not the original
SSVE grammar. Exact SSVE syntax remains backlog issue #116. MiniJinja's own
escaping, undefined-value, whitespace and null behavior apply; for example null
prints `None` by default, and HTML escaping includes `/`. Configure an existing
`minijinja::Environment` through `JinjaEngine::from_environment`, then
`replace_engine("jinja", engine)` for strict undefined handling or native filters.

`Views::helper` supplies application callbacks to `helper('name', argument)`;
`url('~/path')` expands the application path. `anti_forgery()` invokes the
application's `AntiForgeryToken` helper and treats its returned markup as
trusted. That hook alone does not issue or validate CSRF tokens. Keep helpers
small and escape user-controlled values before returning trusted HTML.
`Views::transform` applies ordered application output transforms. Helper or
transform failures and panics flow through the rendering error pipeline.

`ViewLimits` bounds source size, output size, aggregate rendered bytes and SDK
recursion/work. MiniJinja additionally receives a fuel and recursion budget.
Templates and custom callbacks are trusted application code; these controls are
not an operating-system sandbox or a preemptive timeout for arbitrary callbacks.

## Compiled templates

Askama is an application dependency, not a default NancyRx dependency. Derive
its native `Template` and register a `precompiled_typed::<YourModel>` rendering
closure. Explicit and negotiated rendering retain the original typed model;
a mismatched model fails safely instead of downcasting unsafely. Native Rust
compilation checks templates and model access.

See `tests/fixtures/compiled-views` for the standalone runnable application.
`just view-fixtures` builds it, deletes its copied template directory, runs the
binary, compares runtime and compiled output, and verifies a malformed template
fails compilation with a source location. HTTP rendering errors do not expose
compiler diagnostics, template source or source paths.

Backend references: [MiniJinja](https://docs.rs/minijinja/3.1.0/minijinja/),
[Askama](https://docs.rs/askama/0.16.1/askama/).
