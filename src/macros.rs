/// Build a module using a small block DSL over the ordinary method API.
///
/// The module prefix and route paths are string literals. Each declaration ends
/// with a semicolon. Supported declarations include all HTTP verb methods, `before` and `include`.
/// Available with the opt-in `macros` Cargo feature.
///
/// ```
/// use nancyrx::nancy;
///
/// let app = nancy! {
///     "/" {
///         get "/" => "Hello, world!";
///     }
/// };
/// ```
///
/// A route body is evaluated for each matching request. Use `|ctx|` to read the
/// context; the macro supplies its type. Before hooks return an optional response.
///
/// ```
/// use nancyrx::{StatusCode, nancy};
///
/// let greetings = nancy! {
///     "/greetings" {
///         before => |ctx| {
///             (ctx.header("x-demo-key") != Some("nancy"))
///                 .then_some(StatusCode::FORBIDDEN)
///         };
///         get "/hello/{name}" => |ctx| format!("Hello, {}!", ctx.params["name"]);
///     }
/// };
///
/// let app = nancy! {
///     "/" {
///         include greetings;
///         get "/" => "Home";
///     }
/// }.get("/health", || "Ready");
/// ```
///
/// Handlers and hooks become `move` closures. Normal Rust ownership applies:
/// clone a shared `Arc` before using it in multiple closures. Included module
/// expressions are evaluated once during construction. Return values, route
/// validation and module scope are exactly those of [`crate::Nancy`].
/// Async routes use `=> async |ctx| { ... };` or `=> async { ... };`.
/// Path literals are validated when constructing the application.
///
/// Unsupported declarations fail to compile:
///
/// ```compile_fail
/// use nancyrx::nancy;
/// let app = nancy! { "/" { brew "/" => "Unknown method"; } };
/// ```
///
/// Declarations require a semicolon, including the last one:
///
/// ```compile_fail
/// use nancyrx::nancy;
/// let app = nancy! { "/" { get "/" => "Missing semicolon" } };
/// ```
///
/// Computed prefixes use the method API rather than this literal-oriented DSL:
///
/// ```compile_fail
/// use nancyrx::nancy;
/// let prefix = "/greetings";
/// let app = nancy! { prefix { get "/" => "Hello"; } };
/// ```
#[macro_export]
macro_rules! nancy {
    (@method get) => { $crate::Method::GET };
    (@method post) => { $crate::Method::POST };
    (@method put) => { $crate::Method::PUT };
    (@method patch) => { $crate::Method::PATCH };
    (@method delete) => { $crate::Method::DELETE };
    (@method head) => { $crate::Method::HEAD };
    (@method options) => { $crate::Method::OPTIONS };
    (@build $module:expr; $verb:ident $path:literal => async |$ctx:ident| $body:block; $($rest:tt)*) => {
        $crate::nancy! { @build $module.route_async($crate::nancy!(@method $verb), $path, move |$ctx: $crate::Context<'static>| async move $body); $($rest)* }
    };
    (@build $module:expr; $verb:ident $path:literal => async |$ctx:ident| $body:expr; $($rest:tt)*) => {
        $crate::nancy! { @build $module.route_async($crate::nancy!(@method $verb), $path, move |$ctx: $crate::Context<'static>| async move { $body }); $($rest)* }
    };
    (@build $module:expr; $verb:ident $path:literal => async $body:block; $($rest:tt)*) => {
        $crate::nancy! { @build $module.route_async($crate::nancy!(@method $verb), $path, move || async move $body); $($rest)* }
    };
    (@build $module:expr; $verb:ident $path:literal when |$predicate_ctx:ident| $condition:expr => |$ctx:ident| $body:expr; $($rest:tt)*) => {
        $crate::nancy! { @build $module.route_when($crate::nancy!(@method $verb),$path,move |$predicate_ctx:&$crate::Context<'_>|$condition,move |$ctx:&$crate::Context<'_>|$body); $($rest)* }
    };
    (@build $module:expr; $verb:ident $path:literal when |$ctx:ident| $condition:expr => $body:expr; $($rest:tt)*) => {
        $crate::nancy! { @build $module.route_when($crate::nancy!(@method $verb),$path,move |$ctx:&$crate::Context<'_>|$condition,move ||$body); $($rest)* }
    };

    (@build $module:expr;) => {
        $module
    };
    (@build $module:expr; $verb:ident $path:literal => |$ctx:ident| $body:expr; $($rest:tt)*) => {
        $crate::nancy! {
            @build $module.$verb($path, move |$ctx: &$crate::Context<'_>| $body);
            $($rest)*
        }
    };
    (@build $module:expr; $verb:ident $path:literal => $body:expr; $($rest:tt)*) => {
        $crate::nancy! {
            @build $module.$verb($path, move || $body);
            $($rest)*
        }
    };
    (@build $module:expr; before => |$ctx:ident| $body:expr; $($rest:tt)*) => {
        $crate::nancy! {
            @build $module.before(move |$ctx: &$crate::Context<'_>| $body);
            $($rest)*
        }
    };
    (@build $module:expr; include $included:expr; $($rest:tt)*) => {
        $crate::nancy! {
            @build $module.include($included);
            $($rest)*
        }
    };
    (@build $module:expr; $($invalid:tt)+) => {
        compile_error!("expected `get \"/path\" => response;`, `get \"/path\" => |ctx| response;`, `before => |ctx| optional_response;`, or `include module;`")
    };
    ($prefix:literal { $($declarations:tt)* }) => {
        $crate::nancy! {
            @build $crate::Nancy::new($prefix);
            $($declarations)*
        }
    };
    ($($invalid:tt)*) => {
        compile_error!("expected `nancy! { \"/prefix\" { declarations } }`")
    };
}
