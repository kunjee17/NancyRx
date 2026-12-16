//! A composable Nancy 2.x-inspired web framework on Tower.
//!
//! ```
//! use nancyrx::Nancy;
//!
//! let app = Nancy::new("/").get("/", || "Hello, world!");
//! ```
//!
//! Supports synchronous and async handlers, named captures and module
//! before hooks. Modules compose through [`Nancy::include`].

#![doc = include_str!("../docs/nancyfx-guide.md")]
#![cfg_attr(
    not(feature = "macros"),
    doc = r#"
The `nancy!` DSL requires the opt-in `macros` feature. The builder is always available.

```compile_fail
use nancyrx::nancy;
```
"#
)]

mod asynchronous;
mod authentication;
mod binding;
mod binding_guard;
mod binding_policy;
mod binding_updates;
mod bindings;
mod body;
mod browser;
#[cfg(feature = "testing")]
mod browser_flow;
mod cache;
mod catalog;
mod constraints;
mod context;
mod cookies;
mod cryptography;
mod csrf;
mod culture;
mod dependencies;
#[cfg(feature = "diagnostics")]
mod diagnostics;
mod environment;
mod errors;
mod form_deserializer;
mod formatters;
mod forms_auth;
mod handler;
mod hosting;
mod identity;
mod jinja_views;
mod json_binding;
mod lifecycle;
mod localization;
#[cfg(feature = "macros")]
mod macros;
mod metadata;
mod module_pipeline;
mod multipart;
mod negotiation;
mod optional;
#[cfg(any(feature = "testing", feature = "diagnostics"))]
mod output_limit;
mod params;
mod pass_through;
mod pattern;
mod pipeline;
mod proxy;
mod resources;
mod response;
mod routing;
mod security;
mod selection;
mod serializers;
mod server;
mod sessions;
mod static_content;
#[cfg(feature = "testing")]
mod testing;
#[cfg(feature = "tls")]
mod tls;
mod tracing;
mod transport;
mod upgrades;
mod urls;
mod validated_handler;
mod validation;
mod validation_rules;
mod view_sources;
mod views;
#[cfg(feature = "websockets")]
mod websockets;
mod xml_binding;

use std::collections::HashSet;
use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll};

pub use hyper::Method;
use hyper::Request;
use hyper::body::Bytes;
use hyper::header::{ALLOW, CONTENT_TYPE, HeaderValue};
use tokio::net::ToSocketAddrs;
use tower::Service;

pub use asynchronous::{AsyncRouteHandler, CancellationToken, RequestControl, ResponseFuture};
pub use authentication::{
    Authentication, BasicAuthentication, BasicPrompt, Https, TransportSecurity,
};
pub use binding::{BindingConfiguration, BindingError, FieldError};
pub use binding_policy::{BindingConfig, BindingReport, CollectionUpdate};
pub use bindings::{BindingRegistrationError, BindingValue, Bindings};
pub use browser::{Browser, BrowserError, BrowserRequest, BrowserResponse};
pub use catalog::ModuleCatalog;
pub use constraints::{Constraint, ConstraintValue, RouteDateTime, RouteVersion};
pub use context::Context;
pub use cookies::{CookieSettings, RequestCookies, SameSite};
pub use cryptography::{
    AesGcmEncryption, AuthenticationCodeProvider, Cryptography, EncryptionProvider, KeyBytes,
    KeyGenerator, KeyMaterial, KeyProvider, KeyRing, NoEncryption, ProtectionError, Sha256Hmac,
    SystemKeyGenerator,
};
pub use csrf::Csrf;
pub use dependencies::{
    Dependencies, DependencyBuilder, DependencyError, DependencyLifetime, DependencyResolver,
    DependencyScope, DependencyValue,
};
#[cfg(feature = "diagnostics")]
pub use diagnostics::{
    DiagnosticArgument, DiagnosticArgumentKind, DiagnosticCommand, DiagnosticCommandInfo,
    DiagnosticError, Diagnostics, DiagnosticsService,
};
pub use environment::{
    ComponentConfiguration, ConfigurationError, DiagnosticsConfiguration, Environment,
    EnvironmentBuilder, JsonConfiguration, TraceConfiguration, ViewConfiguration, XmlConfiguration,
};
pub use forms_auth::FormsAuthentication;
pub use handler::RouteHandler;
#[doc(hidden)]
pub use handler::WithContext;
pub use hosting::{ConnectionInfo, Host, HostError, HostReport, RunningHost};
pub use hyper::StatusCode;
pub use identity::{Authorization, Claim, ClaimRequirement, Identity, Principal};
pub use lifecycle::{Application, Bootstrapper, Cleanup, LifecycleError, RequestInfo};
pub use metadata::{MetadataModule, RouteId, RouteMetadata};
pub use module_pipeline::ModuleEndpoint;
pub use multipart::{MultipartConfiguration, MultipartData, UploadedFile};
pub use params::{ParameterError, ParameterValue, Parameters};
pub use pass_through::PassThrough;
pub use pipeline::{
    ErrorStage, IntoPipelineCompletion, IntoPipelineResponse, Pipeline, PipelineError,
    PipelineStage, RequestError,
};
pub use proxy::{ExternalRequest, TrustedProxies};
pub use response::{ResponseBuilder, response};
pub use routing::{
    MatchInput, ResolveRequest, RouteCandidate, RouteConfiguration, RouteMatcher,
    RouteMatcherFactory, RouteResolver, RoutingError,
};
pub use rust_decimal::Decimal;
pub use security::{SecurityClock, SecurityError};
pub use selection::{ConditionError, IntoCondition, RouteAmbiguity};
pub use server::serve;
pub use sessions::{JsonSessionSerializer, Session, SessionSerializer, Sessions};
#[cfg(feature = "testing")]
pub use testing::{BrowserFixture, HtmlAssertions, TestMetadata};
#[cfg(feature = "tls")]
pub use tls::{ClientAuthentication, ClientCertificates, Tls, rustls};
pub use tracing::{RequestTrace, RequestTracing, TraceEvent, TraceOutcome, TracePhase};
pub use transport::{BodyFuture, HttpBody, RequestBody, TransportConfiguration};
pub use urls::{HttpLinks, Url, UrlError, encode_component};
pub use uuid::Uuid;
pub use validated_handler::{AsyncValidatedHandler, ValidatedHandler};
pub use validation::{
    ModelError, ValidationContext, ValidationError, ValidationFailure, ValidationLocale,
    ValidationRegistrationError, ValidationResult, Validator, Validators,
};
pub use validation_rules::{RuleDescription, Rules, TextRule};
#[cfg(feature = "websockets")]
pub use websockets::{WebSocket, WebSocketMessage, WebSocketOptions};

pub use body::{Body, BodyError, file, materialize};

/// An explicit HTTP response, available when a handler needs custom metadata.
pub type Response = hyper::Response<Body>;

/// Convert a handler's return value into an HTTP response.
pub trait IntoResponse {
    fn into_response(self) -> Response;
}

impl IntoResponse for &'static str {
    fn into_response(self) -> Response {
        text_response(Bytes::from_static(self.as_bytes()), StatusCode::OK)
    }
}

impl IntoResponse for String {
    fn into_response(self) -> Response {
        text_response(Bytes::from(self), StatusCode::OK)
    }
}

impl<B> IntoResponse for hyper::Response<B>
where
    B: hyper::body::Body<Data = Bytes> + Send + 'static,
    B::Error: Into<BodyError>,
{
    fn into_response(self) -> Response {
        self.map(Body::from_http)
    }
}

impl IntoResponse for StatusCode {
    fn into_response(self) -> Response {
        let mut response = Response::new(Body::new(Bytes::new()));
        *response.status_mut() = self;
        response
    }
}

type Handler = Arc<dyn Fn(Context<'static>) -> ResponseFuture + Send + Sync>;
type BeforeHook = Arc<dyn Fn(&Context<'_>) -> Option<Response> + Send + Sync>;
type Predicate = Arc<dyn Fn(&Context<'_>) -> Result<bool, ConditionError> + Send + Sync>;
type StateFactory = Arc<dyn Fn(&Context<'_>) + Send + Sync>;

/// A logical route's description, available for inspection and on request context.
#[derive(Clone, Debug)]
pub struct RouteInfo {
    pub id: RouteId,
    pub name: Option<String>,
    pub description: Option<String>,
    pub metadata: RouteMetadata,
    pub normalized_pattern: String,
    pub method: Method,
    pub pattern: String,
    pub module_prefix: String,
    pub module_identity: Option<String>,
}

#[derive(Clone)]
struct Route {
    security: security::SecurityScope,
    condition: Option<Predicate>,
    module_tag: Arc<()>,
    module_order: usize,
    declaration_order: usize,
    defaults: Parameters,
    handler: Handler,
    pipeline: Pipeline,
    middleware: Option<module_pipeline::Middleware>,
    before: Arc<Vec<BeforeHook>>,
    description: Arc<RouteInfo>,
    state: Arc<Vec<StateFactory>>,
}

#[derive(Clone)]
pub struct RouteCache {
    id: u64,
    entries: Vec<(pattern::Pattern, Route)>,
    custom: Vec<Option<Arc<dyn RouteMatcher>>>,
}

/// A group of routes under an application-relative URL prefix.
///
/// Clones share routes and handlers. Adding routes to a clone leaves the original
/// unchanged. Handlers run on the async executor and should not block it.
/// The service is always ready, infallible and `Send + Sync`; readiness/errors of
/// outer Tower middleware are independent and are respected by [`serve`].
#[derive(Clone)]
pub struct Nancy {
    module_security: security::SecurityScope,
    request_timeout: Option<std::time::Duration>,
    status_handlers: errors::StatusHandlers,
    module_pipeline: Pipeline,
    module_middleware: Option<module_pipeline::Middleware>,
    global_pipeline: Pipeline,
    dependencies: Dependencies,
    environment: Arc<Environment>,
    prefix: Arc<str>,
    routes: Arc<RouteCache>,
    own_paths: Arc<Vec<usize>>,
    before: Arc<Vec<BeforeHook>>,
    state: Arc<Vec<StateFactory>>,
    identity: Option<String>,
    module_ids: Arc<HashSet<String>>,
    constraints: Arc<constraints::Registry>,
    module_tag: Arc<()>,
    configuration: Arc<RouteConfiguration>,
    matcher: Option<Arc<dyn RouteMatcherFactory>>,
    resolver: Option<Arc<dyn RouteResolver>>,
}

impl Nancy {
    /// Create a module. A trailing slash on the prefix is normalized away.
    ///
    /// # Panics
    ///
    /// Panics if the prefix is not absolute or contains a query or fragment.
    pub fn new(prefix: &str) -> Self {
        validate_path(prefix);
        Self {
            module_security: security::SecurityScope::default(),
            request_timeout: None,
            status_handlers: errors::StatusHandlers::default(),
            module_pipeline: Pipeline::default(),
            module_middleware: None,
            global_pipeline: Pipeline::default(),
            dependencies: Dependencies::default(),
            environment: Arc::new(
                Environment::builder()
                    .build()
                    .expect("valid default environment"),
            ),
            prefix: Arc::from(prefix.trim_end_matches('/')),
            routes: Arc::new(RouteCache::default()),
            own_paths: Arc::new(Vec::new()),
            before: Arc::new(Vec::new()),
            state: Arc::new(Vec::new()),
            identity: None,
            module_ids: Arc::new(HashSet::new()),
            constraints: Arc::new(constraints::Registry::default()),
            module_tag: Arc::new(()),
            configuration: Arc::new(RouteConfiguration::default()),
            matcher: None,
            resolver: None,
        }
    }

    /// Register a GET route relative to this module's prefix.
    ///
    /// Return a string for plain text, or an explicit [`Response`]. A route `/`
    /// in a module `/api` matches `/api` and `/api/` with default normalization.
    /// Strict configuration keeps empty segments significant.
    /// Named captures use `{name}`. Read them with `|ctx: &Context|` and
    /// `ctx.params["name"]`, or use `||` when no context is needed.
    ///
    /// # Panics
    ///
    /// Panics for an invalid path or a duplicate fully qualified GET route.
    pub fn get<F, Args>(self, path: &str, handler: F) -> Self
    where
        F: RouteHandler<Args>,
    {
        self.route(Method::GET, path, handler)
    }

    /// Register an arbitrary HTTP method under this module prefix.
    pub fn route<F, Args>(self, method: Method, path: &str, handler: F) -> Self
    where
        F: RouteHandler<Args>,
    {
        self.register_route(method, path, handler, None)
    }

    fn register_route<F, Args>(
        self,
        method: Method,
        path: &str,
        handler: F,
        condition: Option<Predicate>,
    ) -> Self
    where
        F: RouteHandler<Args>,
    {
        self.register_handler(
            method,
            path,
            Arc::new(move |ctx| Box::pin(std::future::ready(handler.respond(&ctx)))),
            condition,
        )
    }
    fn register_handler(
        mut self,
        method: Method,
        path: &str,
        handler: Handler,
        condition: Option<Predicate>,
    ) -> Self {
        optional::validate(path);
        let path = format!("{}{path}", self.prefix);
        let route = Route {
            security: self.module_security.clone(),
            condition,
            pipeline: self.module_pipeline.clone(),
            middleware: self.module_middleware.clone(),
            module_tag: Arc::clone(&self.module_tag),
            module_order: 0,
            declaration_order: self.own_paths.len(),
            defaults: Parameters::default(),
            handler,
            before: Arc::clone(&self.before),
            description: Arc::new(RouteInfo {
                id: metadata::next_route_id(),
                name: None,
                description: None,
                metadata: RouteMetadata::default(),
                normalized_pattern: metadata::normalized_template(&path, &self.configuration),
                method: method.clone(),
                pattern: path.clone(),
                module_prefix: if self.prefix.is_empty() {
                    "/".into()
                } else {
                    self.prefix.to_string()
                },
                module_identity: self.identity.clone(),
            }),
            state: Arc::clone(&self.state),
        };
        for (variant, defaults) in optional::expand(&path) {
            let route = Route {
                defaults,
                ..route.clone()
            };
            let index = self.register(variant, route);
            Arc::make_mut(&mut self.own_paths).push(index);
        }
        self
    }

    /// Register a POST route relative to this module prefix.
    pub fn post<F, Args>(self, path: &str, handler: F) -> Self
    where
        F: RouteHandler<Args>,
    {
        self.route(Method::POST, path, handler)
    }

    /// Register a PUT route relative to this module prefix.
    pub fn put<F, Args>(self, path: &str, handler: F) -> Self
    where
        F: RouteHandler<Args>,
    {
        self.route(Method::PUT, path, handler)
    }

    /// Register a PATCH route relative to this module prefix.
    pub fn patch<F, Args>(self, path: &str, handler: F) -> Self
    where
        F: RouteHandler<Args>,
    {
        self.route(Method::PATCH, path, handler)
    }

    /// Register a DELETE route relative to this module prefix.
    pub fn delete<F, Args>(self, path: &str, handler: F) -> Self
    where
        F: RouteHandler<Args>,
    {
        self.route(Method::DELETE, path, handler)
    }

    /// Register a HEAD route relative to this module prefix.
    pub fn head<F, Args>(self, path: &str, handler: F) -> Self
    where
        F: RouteHandler<Args>,
    {
        self.route(Method::HEAD, path, handler)
    }

    /// Register a OPTIONS route relative to this module prefix.
    pub fn options<F, Args>(self, path: &str, handler: F) -> Self
    where
        F: RouteHandler<Args>,
    {
        self.route(Method::OPTIONS, path, handler)
    }

    /// Add an ordered before hook to this module's own routes.
    ///
    /// Return `None` to continue or `Some(value)` to respond immediately. Hooks
    /// see decoded captures and run only after the route and method match.
    /// Registration order relative to `get` does not affect their scope.
    /// Included modules retain their independent hooks; this is not a global
    /// application hook. Callbacks are synchronous and must not block.
    ///
    /// ```
    /// use nancyrx::{Context, Nancy, StatusCode};
    ///
    /// let app = Nancy::new("/greetings")
    ///     .before(|ctx| {
    ///         (ctx.header("x-demo-key") != Some("nancy"))
    ///             .then_some(StatusCode::FORBIDDEN)
    ///     })
    ///     .get("/hello/{name}", |ctx: &Context| {
    ///         format!("Hello, {}!", ctx.params["name"])
    ///     });
    /// ```
    pub fn before<F, R>(mut self, hook: F) -> Self
    where
        F: Fn(&Context<'_>) -> Option<R> + Send + Sync + 'static,
        R: IntoResponse,
    {
        Arc::make_mut(&mut self.before).push(Arc::new(move |ctx| {
            hook(ctx).map(IntoResponse::into_response)
        }));
        let routes = routing::cache_mut(&mut self.routes);
        for path in self.own_paths.iter() {
            routes.entries[*path].1.before = Arc::clone(&self.before);
        }
        self
    }

    /// Include another module, preserving its own application-relative prefix.
    ///
    /// ```
    /// use nancyrx::Nancy;
    ///
    /// fn health() -> Nancy {
    ///     Nancy::new("/health").get("/ready", || "Ready")
    /// }
    ///
    /// let app = Nancy::new("/")
    ///     .get("/", || "Hello, world!")
    ///     .include(health());
    /// ```
    ///
    /// # Panics
    ///
    /// Panics if an included route conflicts with an existing GET route.
    pub fn include(mut self, module: Nancy) -> Self {
        for id in module.module_ids.iter() {
            assert!(
                Arc::make_mut(&mut self.module_ids).insert(id.clone()),
                "duplicate module identity: {id}"
            );
        }
        for (pattern, route) in module.routes.entries.iter() {
            self.register_compiled(pattern.clone(), route.clone());
        }
        self
    }

    /// Set this module's explicit identity; included modules retain their identities.
    pub fn named(mut self, id: &str) -> Self {
        catalog::validate_identity(id);
        let ids = Arc::make_mut(&mut self.module_ids);
        if let Some(previous) = &self.identity {
            ids.remove(previous);
        }
        assert!(ids.insert(id.to_owned()), "duplicate module identity: {id}");
        self.identity = Some(id.to_owned());
        for path in self.own_paths.iter() {
            Arc::make_mut(
                &mut routing::cache_mut(&mut self.routes).entries[*path]
                    .1
                    .description,
            )
            .module_identity = self.identity.clone();
        }
        self
    }

    /// Supply isolated request state before hooks. An upstream typed value wins.
    pub fn state<T, F>(mut self, factory: F) -> Self
    where
        T: Clone + Send + Sync + 'static,
        F: Fn() -> T + Send + Sync + 'static,
    {
        Arc::make_mut(&mut self.state).push(Arc::new(move |ctx| {
            if ctx.extension::<T>().is_none() {
                ctx.insert(factory());
            }
        }));
        for path in self.own_paths.iter() {
            routing::cache_mut(&mut self.routes).entries[*path].1.state = Arc::clone(&self.state);
        }
        self
    }

    /// Register a parameterized constraint factory before declaring its routes.
    pub fn constraint(
        mut self,
        name: &str,
        factory: impl Fn(&[String]) -> Result<Constraint, String> + Send + Sync + 'static,
    ) -> Self {
        Arc::make_mut(&mut self.constraints).register(name, factory);
        self
    }

    /// Use explicitly registered HEAD routes instead of mapping HEAD to GET.
    pub fn explicit_head_routing(self, enabled: bool) -> Self {
        let mut config = self.configuration.as_ref().clone();
        config.explicit_head_routing = enabled;
        self.routing_config(config)
    }
    /// Return 404 instead of 405 for paths registered under another method.
    pub fn disable_method_not_allowed_responses(self, enabled: bool) -> Self {
        let mut config = self.configuration.as_ref().clone();
        config.disable_method_not_allowed_responses = enabled;
        self.routing_config(config)
    }

    /// Inspect route descriptions without invoking any handler or state factory.
    pub fn routes(&self) -> Vec<&RouteInfo> {
        self.routes.descriptions()
    }

    /// Bind a native HTTP/1 listener and serve this module until cancelled.
    ///
    /// For an existing listener or a module wrapped in Tower middleware, use
    /// [`serve`]. Graceful draining is not implemented in this prototype.
    pub async fn run(self, address: impl ToSocketAddrs) -> std::io::Result<()> {
        let listener = tokio::net::TcpListener::bind(address).await?;
        serve(listener, self).await
    }

    fn register(&mut self, path: String, route: Route) -> usize {
        let compiled = pattern::Pattern::compile(&path, &self.constraints);
        self.register_compiled(compiled, route)
    }

    fn register_compiled(&mut self, mut compiled: pattern::Pattern, mut route: Route) -> usize {
        compiled.configure(&self.configuration);
        Arc::make_mut(&mut route.description).normalized_pattern =
            metadata::normalized_template(&route.description.pattern, &self.configuration);
        let custom = routing::compile_custom(
            &self.matcher,
            &compiled,
            &route.description,
            &self.configuration,
        );
        let path = &compiled.template;
        let routes = routing::cache_mut(&mut self.routes);
        let method = &route.description.method;
        for (pattern, existing) in &routes.entries {
            if existing.description.method == *method
                && ((existing.condition.is_none() && route.condition.is_none())
                    || (Arc::ptr_eq(&existing.module_tag, &route.module_tag)
                        && existing.declaration_order == route.declaration_order))
            {
                assert!(
                    pattern.template != *path,
                    "duplicate {method} route: {path}"
                );
                assert!(
                    pattern.shape != compiled.shape,
                    "invalid or conflicting {method} route {path}: equivalent capture shape"
                );
            }
        }
        route.module_order = routes
            .entries
            .iter()
            .find(|(_, r)| Arc::ptr_eq(&r.module_tag, &route.module_tag))
            .map(|(_, r)| r.module_order)
            .unwrap_or(routes.entries.len());
        let index = routes.entries.len();
        routes.entries.push((compiled, route));
        routes.custom.push(custom);
        index
    }

    async fn dispatch(&self, mut request: Request<Bytes>) -> Response {
        dependencies::attach(self, &mut request);
        self.dispatch_pipeline(&request).await
    }

    async fn dispatch_core(
        &self,
        request: &Request<Bytes>,
        execution: &mut pipeline::Execution,
    ) -> Response {
        if let Some((path, media)) =
            negotiation::extension(&execution.context, request.uri().path())
        {
            let mut stripped = request.clone();
            let uri = format!(
                "{}{}",
                path,
                request
                    .uri()
                    .query()
                    .map(|q| format!("?{q}"))
                    .unwrap_or_default()
            );
            if let Ok(uri) = uri.parse() {
                *stripped.uri_mut() = uri;
                if stripped.extensions().get::<OriginalRequestUri>().is_none() {
                    stripped
                        .extensions_mut()
                        .insert(OriginalRequestUri(request.uri().clone()));
                }
                stripped
                    .extensions_mut()
                    .insert(negotiation::ExtensionMedia(media));
                let response = self.dispatch_selected(&stripped, execution).await;
                if response.status() != StatusCode::NOT_FOUND
                    || execution.context.resolved_route().is_some()
                {
                    return response;
                }
            }
        }
        self.dispatch_selected(request, execution).await
    }
    async fn dispatch_selected(
        &self,
        request: &Request<Bytes>,
        execution: &mut pipeline::Execution,
    ) -> Response {
        if request.uri().path().len() > 16384 {
            return StatusCode::URI_TOO_LONG.into_response();
        }
        let Some(raw_path) = self.configuration.strip_base(request.uri().path()) else {
            return text_response(Bytes::from_static(b"Not found\n"), StatusCode::NOT_FOUND);
        };
        let Ok(mut decoded_path) = pattern::decode_path(raw_path) else {
            return text_response(
                Bytes::from_static(b"Invalid path parameter\n"),
                StatusCode::BAD_REQUEST,
            );
        };
        if self.configuration.normalize_empty_segments {
            decoded_path.retain(|segment| !segment.is_empty());
        }
        let input = MatchInput {
            raw_path,
            segments: &decoded_path,
        };
        let mut matches: Vec<_> = self
            .routes
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, (pattern, _))| {
                let params = if let Some(matcher) = &self.routes.custom[index] {
                    matcher.capture(&input)
                } else {
                    pattern.capture(&decoded_path)
                };
                params.map(|params| (index, params))
            })
            .collect();
        matches.sort_by(|(a, _), (b, _)| {
            let (ap, ar) = &self.routes.entries[*a];
            let (bp, br) = &self.routes.entries[*b];
            bp.score
                .cmp(&ap.score)
                .then_with(|| ar.module_order.cmp(&br.module_order))
                .then_with(|| br.declaration_order.cmp(&ar.declaration_order))
        });
        let method =
            if request.method() == Method::HEAD && !self.configuration.explicit_head_routing {
                &Method::GET
            } else {
                request.method()
            };
        if let Some(resolver) = &self.resolver {
            let candidates: Vec<_> = matches
                .iter()
                .map(|(index, params)| RouteCandidate {
                    route: &self.routes.entries[*index].1.description,
                    params,
                    score: self.routes.entries[*index].0.score,
                })
                .collect();
            let resolve_request = ResolveRequest {
                method: request.method(),
                effective_method: method,
                uri: request.uri(),
                headers: request.headers(),
            };
            let order = match resolver.resolve(&resolve_request, &candidates) {
                Ok(order) => order,
                Err(error) => {
                    return pipeline::error_response(RequestError::new(
                        ErrorStage::Routing,
                        error.to_string(),
                    ));
                }
            };
            let mut seen = HashSet::new();
            if order
                .iter()
                .any(|index| *index >= matches.len() || !seen.insert(*index))
            {
                return pipeline::error_response(RequestError::new(
                    ErrorStage::Routing,
                    "invalid resolver selection",
                ));
            }
            matches = order
                .into_iter()
                .map(|index| matches[index].clone())
                .collect();
        }
        let mut method_matched = false;
        for (index, params) in &matches {
            let route = &self.routes.entries[*index].1;
            if route.description.method != *method {
                continue;
            }
            method_matched = true;
            let Ok(mut context) = Context::for_request(
                request,
                params.clone(),
                &route.description,
                &route.defaults,
                &self.configuration.application_base,
                &self.environment,
            ) else {
                return text_response(
                    Bytes::from_static(b"Invalid path parameter\n"),
                    StatusCode::BAD_REQUEST,
                );
            };
            context.use_state(execution.context.state().fork());
            match route
                .condition
                .as_ref()
                .map(|condition| condition(&context))
                .unwrap_or(Ok(true))
            {
                Ok(true) => {
                    execution.context = context.clone();
                    tracing::route(&context);
                    #[cfg(feature = "testing")]
                    testing::route(&context);
                    return route.respond(context).await;
                }
                Ok(false) => continue,
                Err(error) => {
                    return pipeline::error_response(RequestError::new(
                        ErrorStage::Condition,
                        error.to_string(),
                    ));
                }
            }
        }
        if method_matched {
            return text_response(Bytes::from_static(b"Not found\n"), StatusCode::NOT_FOUND);
        }
        let mut allowed: Vec<_> = matches
            .iter()
            .map(|(index, _)| self.routes.entries[*index].1.description.method.as_str())
            .collect();
        allowed.sort_unstable();
        allowed.dedup();
        if request.method() == Method::OPTIONS {
            let mut response = StatusCode::OK.into_response();
            response
                .headers_mut()
                .insert(ALLOW, HeaderValue::from_str(&allowed.join(", ")).unwrap());
            return response;
        }
        if allowed.is_empty() || self.configuration.disable_method_not_allowed_responses {
            return text_response(Bytes::from_static(b"Not found\n"), StatusCode::NOT_FOUND);
        }
        let mut response = text_response(
            Bytes::from_static(b"Method not allowed\n"),
            StatusCode::METHOD_NOT_ALLOWED,
        );
        response
            .headers_mut()
            .insert(ALLOW, HeaderValue::from_str(&allowed.join(", ")).unwrap());
        response
    }
}

impl<B: RequestBody> Service<Request<B>> for Nancy {
    type Response = Response;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response, Infallible>> + Send>>;

    fn poll_ready(&mut self, _: &mut TaskContext<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, mut request: Request<B>) -> Self::Future {
        let app = self.clone();
        let mut trace = tracing::TraceGuard::begin(&mut request, &app.environment);
        let parent = request
            .extensions()
            .get::<RequestControl>()
            .cloned()
            .unwrap_or_default();
        let control = parent.child(app.request_timeout);
        request.extensions_mut().insert(control.clone());
        let guard = control.cancellation.clone().drop_guard();
        Box::pin(async move {
            let mut guard = Some(guard);
            let head = request.method() == Method::HEAD;
            let (parts, body) = request.into_parts();
            let mut metadata = Request::new(Bytes::new());
            *metadata.method_mut() = parts.method.clone();
            *metadata.uri_mut() = parts.uri.clone();
            *metadata.version_mut() = parts.version;
            *metadata.headers_mut() = parts.headers.clone();
            *metadata.extensions_mut() = parts.extensions.clone();
            let work = async {
                let mut parts = parts;
                let limit = app
                    .configuration::<TransportConfiguration>()
                    .cloned()
                    .unwrap_or_default()
                    .max_body_bytes;
                let bytes = match body.read(limit).await {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        parts.extensions.insert(error);
                        Bytes::new()
                    }
                };
                if let Some(session) = parts.extensions.get::<tracing::TraceSession>() {
                    session.event(tracing::TracePhase::BodyRead, None);
                }
                app.dispatch(Request::from_parts(parts, bytes)).await
            };
            let response = match control.run(work).await {
                Ok(response) => response,
                Err(error) => {
                    if let Some(session) = metadata.extensions().get::<tracing::TraceSession>() {
                        session.event(
                            tracing::TracePhase::Error,
                            Some(format!("{:?}", error.stage)),
                        );
                    }
                    app.control_response(&metadata, error)
                }
            };
            let response = response::finalize(response);
            let mut response = if head {
                response::head(response)
            } else {
                response
            };
            if response.body().is_streaming() {
                response
                    .body_mut()
                    .controlled(control, guard.take().unwrap());
            }
            trace.response(&mut response);
            if response.body().is_streaming() {
                response.body_mut().traced(trace);
            } else {
                trace.finish(tracing::TraceOutcome::Completed);
            }
            Ok(response)
        })
    }
}

fn validate_path(path: &str) {
    assert!(
        path.starts_with('/') && !path.contains(['?', '#']),
        "module prefixes and route paths must start with '/' and contain no query or fragment"
    );
}

fn text_response(body: Bytes, status: StatusCode) -> Response {
    let mut response = Response::new(Body::new(body));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    if status.is_success() {
        response
    } else {
        errors::generated(response)
    }
}

pub use formatters::{
    Json, Redirect, TextEncoding, Xml, attachment, encoded_text, html, redirect, text,
};
pub use serializers::{RepresentationError, Serializers};

pub use negotiation::{
    MatchResult, NegotiationConfiguration, Negotiator, OriginalRequestUri, ProcessorContext,
    ProcessorMatch, ResponseProcessor, ResponseProcessors, negotiate,
};

pub use cache::{CachePolicy, JsonpConfiguration};

pub use views::{
    ViewBag, ViewEngine, ViewLimits, ViewModel, ViewRegistrationError, ViewRenderContext,
    ViewSource, ViewSourceProvider, ViewTemplate, Views,
};

pub use culture::{CultureFormatting, CultureSource, Cultures, RequestCulture, SessionCulture};
pub use localization::{TextResourceProvider, TextResources};
pub use resources::{ExecutableRoot, ResourceError, RootPath, RootPathProvider, RootedViews};
pub use static_content::{Favicon, StaticContent};
pub use view_sources::{DirectoryViews, EmbeddedViews};

pub use jinja_views::JinjaEngine;
pub use minijinja;
