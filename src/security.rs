use crate::{
    ComponentConfiguration, Context, IntoResponse, Nancy, RequestError, Response, StatusCode,
};
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurityError(pub &'static str);
impl std::fmt::Display for SecurityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for SecurityError {}
impl IntoResponse for SecurityError {
    fn into_response(self) -> Response {
        request_error(self.0, StatusCode::INTERNAL_SERVER_ERROR).response()
    }
}
pub(crate) fn request_error(code: &str, status: StatusCode) -> RequestError {
    let mut error = RequestError::new(crate::ErrorStage::Before, code);
    error.status = status;
    error
}
#[derive(Clone)]
struct PrivateRequest;
pub(crate) fn mark_private(ctx: &Context<'_>) {
    ctx.insert(PrivateRequest);
}
pub(crate) fn is_private(ctx: &Context<'_>) -> bool {
    ctx.extension::<PrivateRequest>().is_some()
        || ctx.headers().contains_key(http::header::AUTHORIZATION)
        || ctx
            .extension::<crate::Principal>()
            .is_some_and(|p| p.is_authenticated())
}

pub trait SecurityClock: Send + Sync + 'static {
    fn now(&self) -> u64;
}
impl<F: Fn() -> u64 + Send + Sync + 'static> SecurityClock for F {
    fn now(&self) -> u64 {
        self()
    }
}
struct SystemClock;
impl SecurityClock for SystemClock {
    fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}
#[derive(Clone)]
struct Clock(Arc<dyn SecurityClock>);
impl ComponentConfiguration for Clock {}
pub(crate) fn now(ctx: &Context<'_>) -> u64 {
    ctx.environment()
        .get::<Clock>()
        .map(|clock| clock.0.now())
        .unwrap_or_else(|| SystemClock.now())
}
pub(crate) fn expiry(ctx: &Context<'_>, seconds: u64) -> Result<u64, RequestError> {
    now(ctx)
        .checked_add(seconds)
        .filter(|value| *value <= 253402300799)
        .ok_or_else(|| {
            request_error(
                "security_clock_unavailable",
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        })
}
pub(crate) fn valid_time(issued: u64, expires: u64, current: u64) -> bool {
    issued <= current && issued < expires && current < expires
}
impl Nancy {
    pub fn security_clock(mut self, clock: impl SecurityClock) -> Self {
        self.environment = Arc::new(self.environment.updated(Clock(Arc::new(clock))));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}

#[derive(Clone, Default)]
pub(crate) struct SecurityScope {
    pub csrf: bool,
    pub authorization: Option<crate::Authorization>,
    pub authentication: Vec<crate::Authentication>,
    pub https: Option<crate::Https>,
}
#[derive(Clone, Default)]
struct GlobalSecurity(SecurityScope);
impl ComponentConfiguration for GlobalSecurity {}
impl SecurityScope {
    pub(crate) async fn before(&self, ctx: &Context<'_>) -> Result<Option<Response>, RequestError> {
        if let Some(response) = self.https.as_ref().and_then(|https| https.enforce(ctx)) {
            return Ok(Some(response));
        }
        for auth in &self.authentication {
            auth.resolve(ctx).await?;
        }
        if self.csrf {
            crate::csrf::guard(ctx).await?;
        }
        let denial = crate::pipeline::protected(crate::ErrorStage::Before, || {
            Ok(self
                .authorization
                .as_ref()
                .and_then(|policy| policy.denial(&ctx.user())))
        })?;
        Ok(denial.map(IntoResponse::into_response))
    }
    pub(crate) fn after(&self, ctx: &Context<'_>, response: &mut Response) {
        for auth in &self.authentication {
            auth.challenge(ctx, response);
        }
    }
}
pub(crate) async fn before_global(ctx: &Context<'_>) -> Result<Option<Response>, RequestError> {
    ctx.environment()
        .get::<GlobalSecurity>()
        .cloned()
        .unwrap_or_default()
        .0
        .before(ctx)
        .await
}
#[derive(Clone)]
pub(crate) struct ModuleChallenge;
pub(crate) fn transport_guard(ctx: &Context<'_>) -> Option<Response> {
    ctx.environment()
        .get::<GlobalSecurity>()
        .and_then(|config| config.0.https.as_ref())
        .and_then(|https| https.enforce(ctx))
}
pub(crate) fn finish(ctx: &Context<'_>, mut response: Response) -> Response {
    if !response.status().is_server_error()
        && let Err(error) = crate::pipeline::protected(crate::ErrorStage::After, || {
            crate::sessions::persist(ctx).map_err(|_| {
                request_error("session_unavailable", StatusCode::INTERNAL_SERVER_ERROR)
            })
        })
    {
        response = error.response();
    }
    if ctx.extension::<ModuleChallenge>().is_none()
        && let Some(global) = ctx.environment().get::<GlobalSecurity>()
    {
        global.0.after(ctx, &mut response);
    }
    crate::cookies::finish(ctx, &mut response);
    if is_private(ctx) || response.headers().contains_key(http::header::SET_COOKIE) {
        response.headers_mut().insert(
            http::header::CACHE_CONTROL,
            http::HeaderValue::from_static("no-store"),
        );
        response.headers_mut().remove(http::header::ETAG);
        response.headers_mut().remove(http::header::LAST_MODIFIED);
    }
    response
}
impl Nancy {
    pub(crate) fn update_security(mut self, update: impl Fn(&mut SecurityScope)) -> Self {
        update(&mut self.module_security);
        let routes = crate::routing::cache_mut(&mut self.routes);
        for index in self.own_paths.iter() {
            update(&mut routes.entries[*index].1.security);
        }
        self
    }
    pub fn authorize(self, policy: crate::Authorization) -> Self {
        self.update_security(|scope| scope.authorization = Some(policy.clone()))
    }
    pub fn requires_authentication(self) -> Self {
        self.authorize(crate::Authorization::authenticated())
    }
    pub fn authentication(self, auth: crate::Authentication) -> Self {
        self.update_security(|scope| scope.authentication.push(auth.clone()))
    }
    pub fn require_https(self, https: crate::Https) -> Self {
        self.update_security(|scope| scope.https = Some(https.clone()))
    }
    pub fn global_authentication(mut self, auth: crate::Authentication) -> Self {
        let mut config = self
            .environment
            .get::<GlobalSecurity>()
            .cloned()
            .unwrap_or_default();
        config.0.authentication.push(auth);
        self.environment = Arc::new(self.environment.updated(config));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
    pub fn global_https(mut self, https: crate::Https) -> Self {
        let mut config = self
            .environment
            .get::<GlobalSecurity>()
            .cloned()
            .unwrap_or_default();
        config.0.https = Some(https);
        self.environment = Arc::new(self.environment.updated(config));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
    /// Set a policy on an already declared, unambiguous route owned by this module.
    pub fn authorize_route(
        self,
        method: crate::Method,
        path: &str,
        policy: crate::Authorization,
    ) -> Result<Self, SecurityError> {
        self.route_security(method, path, |scope| {
            scope.authorization = Some(policy.clone())
        })
    }
    pub fn cryptography(mut self, crypto: crate::Cryptography) -> Self {
        self.environment = Arc::new(self.environment.updated(crypto));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
    pub fn require_https_route(
        self,
        method: crate::Method,
        path: &str,
        https: crate::Https,
    ) -> Result<Self, SecurityError> {
        self.route_security(method, path, |scope| scope.https = Some(https.clone()))
    }
    fn route_security(
        mut self,
        method: crate::Method,
        path: &str,
        update: impl Fn(&mut SecurityScope),
    ) -> Result<Self, SecurityError> {
        let pattern = format!("{}{path}", self.prefix);
        let indices: Vec<_> = self
            .own_paths
            .iter()
            .copied()
            .filter(|index| {
                let route = &self.routes.entries[*index].1.description;
                route.method == method && route.pattern == pattern
            })
            .collect();
        let ids: std::collections::HashSet<_> = indices
            .iter()
            .map(|index| self.routes.entries[*index].1.description.id)
            .collect();
        if ids.len() != 1 {
            return Err(SecurityError("missing or ambiguous security route"));
        }
        let routes = crate::routing::cache_mut(&mut self.routes);
        for index in indices {
            update(&mut routes.entries[index].1.security);
        }
        Ok(self)
    }
}
