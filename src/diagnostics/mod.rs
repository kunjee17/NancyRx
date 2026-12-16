#![doc = include_str!("../../docs/diagnostics.md")]
//! An explicitly installed, isolated operator dashboard. Disabled by default.
mod auth;
mod commands;
mod dashboard;
use crate::{
    ComponentConfiguration, ConfigurationError, Cryptography, DiagnosticsConfiguration,
    IntoResponse, Nancy, RequestBody, RequestTracing, Response, SecurityClock, SecurityError,
    StatusCode, Views,
};
pub use commands::{
    DiagnosticArgument, DiagnosticArgumentKind, DiagnosticCommand, DiagnosticCommandInfo,
    DiagnosticError,
};
use hyper::Request;
use std::{
    collections::BTreeMap,
    convert::Infallible,
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};

#[derive(Clone)]
pub struct Diagnostics {
    configuration: DiagnosticsConfiguration,
    crypto: Cryptography,
    password: Option<Arc<auth::Password>>,
    secure: bool,
    timeout: Duration,
    max_sessions: usize,
    clock: Option<Arc<dyn SecurityClock>>,
    commands: BTreeMap<String, DiagnosticCommand>,
    views: Views,
}
impl Diagnostics {
    pub fn new(crypto: Cryptography) -> Self {
        Self {
            configuration: DiagnosticsConfiguration::default(),
            crypto,
            password: None,
            secure: true,
            timeout: Duration::from_secs(5),
            max_sessions: 64,
            clock: None,
            commands: BTreeMap::new(),
            views: dashboard::views(),
        }
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.configuration.enabled = enabled;
        self
    }
    pub fn configuration(
        mut self,
        mut configuration: DiagnosticsConfiguration,
    ) -> Result<Self, ConfigurationError> {
        configuration.path = configuration.path.trim_end_matches('/').into();
        configuration.validate()?;
        self.configuration = configuration;
        Ok(self)
    }
    pub fn password(mut self, password: &str) -> Result<Self, SecurityError> {
        self.password = Some(Arc::new(auth::Password::new(password)?));
        Ok(self)
    }
    /// Explicitly permit loopback development/test HTTP. Production defaults require TLS.
    pub fn allow_http(mut self) -> Self {
        self.secure = false;
        self
    }
    pub fn clock(mut self, clock: impl SecurityClock) -> Self {
        self.clock = Some(Arc::new(clock));
        self
    }
    pub fn session_limit(mut self, limit: usize) -> Result<Self, ConfigurationError> {
        if !(1..=256).contains(&limit) {
            return Err(ConfigurationError(
                "diagnostic session limit must be 1..=256".into(),
            ));
        }
        self.max_sessions = limit;
        Ok(self)
    }
    pub fn timeout(mut self, timeout: Duration) -> Result<Self, ConfigurationError> {
        if timeout.is_zero() || timeout > Duration::from_secs(60) {
            return Err(ConfigurationError(
                "diagnostic timeout must be positive and at most 60 seconds".into(),
            ));
        }
        self.timeout = timeout;
        Ok(self)
    }
    pub fn command(mut self, command: DiagnosticCommand) -> Result<Self, ConfigurationError> {
        if self.commands.len() == 64 || self.commands.contains_key(&command.info.name) {
            return Err(ConfigurationError(
                "duplicate command or diagnostic command limit exceeded".into(),
            ));
        }
        self.commands.insert(command.info.name.clone(), command);
        Ok(self)
    }
    pub fn template(mut self, name: &str, source: &str) -> Result<Self, ConfigurationError> {
        self.views = self
            .views
            .template(name, source)
            .map_err(|_| ConfigurationError("invalid diagnostic template".into()))?;
        Ok(self)
    }
    pub fn install(self, mut app: Nancy) -> Result<DiagnosticsService, ConfigurationError> {
        self.configuration.validate()?;
        let prefix = crate::Url::new(&app.configuration.application_base)
            .map_err(|_| ConfigurationError("invalid diagnostic application base".into()))?
            .expand(&format!("~{}", self.configuration.path));
        if self.configuration.enabled
            && app
                .routes
                .entries
                .iter()
                .any(|(_, route)| reserved(&route.description.pattern, &self.configuration.path))
        {
            return Err(ConfigurationError(
                "diagnostic prefix conflicts with an application route".into(),
            ));
        }
        let traces = app
            .environment
            .get::<RequestTracing>()
            .cloned()
            .unwrap_or_default();
        app = app.tracing(traces.clone());
        let dashboard = self
            .password
            .clone()
            .map(|password| dashboard::build(&self, &app, &prefix, password, traces))
            .transpose()?;
        Ok(DiagnosticsService {
            app,
            dashboard,
            prefix,
            enabled: Arc::new(AtomicBool::new(self.configuration.enabled)),
        })
    }
}
fn reserved(path: &str, prefix: &str) -> bool {
    path.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        && path
            .get(prefix.len()..)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}
#[derive(Clone)]
pub struct DiagnosticsService {
    app: Nancy,
    dashboard: Option<Nancy>,
    prefix: String,
    enabled: Arc<AtomicBool>,
}
impl DiagnosticsService {
    pub fn path(&self) -> &str {
        &self.prefix
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }
    /// A per-installation kill switch shared with clones; there is no process-global hook.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }
    pub fn into_inner(self) -> Nancy {
        self.app
    }
}
impl<B: RequestBody> tower::Service<Request<B>> for DiagnosticsService {
    type Response = Response;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response, Infallible>> + Send>>;
    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, mut request: Request<B>) -> Self::Future {
        if self.is_enabled() && reserved(request.uri().path(), &self.prefix) {
            request.extensions_mut().remove::<crate::Principal>();
            request.extensions_mut().remove::<crate::Session>();
            request
                .extensions_mut()
                .remove::<crate::FormsAuthentication>();
            if let Some(dashboard) = &mut self.dashboard {
                return dashboard.call(request);
            }
            return Box::pin(async {
                let mut response = StatusCode::SERVICE_UNAVAILABLE.into_response();
                response
                    .headers_mut()
                    .insert("cache-control", "no-store".parse().unwrap());
                Ok(response)
            });
        }
        self.app.call(request)
    }
}
impl Nancy {
    pub fn diagnostics(
        self,
        diagnostics: Diagnostics,
    ) -> Result<DiagnosticsService, ConfigurationError> {
        diagnostics.install(self)
    }
}
