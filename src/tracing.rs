#![doc = include_str!("../docs/tracing.md")]
//! Bounded, payload-free request diagnostics. No global subscriber is installed.
use crate::{ComponentConfiguration, ConfigurationError, Context, Nancy, TraceConfiguration};
use serde::Serialize;
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Instant,
};

const MAX_EVENTS: usize = 32;
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TracePhase {
    Started,
    BodyRead,
    Before,
    RouteMatched,
    ModuleBefore,
    HandlerStarted,
    HandlerFinished,
    After,
    Error,
    ResponseReady,
    Checkpoint,
    Completed,
    Cancelled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceOutcome {
    Completed,
    Cancelled,
    BodyError,
}
#[derive(Clone, Debug, Serialize)]
pub struct TraceEvent {
    pub phase: TracePhase,
    pub elapsed_micros: u64,
    /// A static framework stage or an explicitly supplied checkpoint label.
    pub label: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct RequestTrace {
    pub id: u64,
    pub method: String,
    pub route: Option<String>,
    pub route_name: Option<String>,
    pub status: Option<u16>,
    pub outcome: TraceOutcome,
    pub elapsed_micros: u64,
    pub events: Vec<TraceEvent>,
    pub dropped_events: usize,
}
type Observer = Arc<dyn Fn(&RequestTrace) + Send + Sync>;
struct Store {
    enabled: AtomicBool,
    capacity: usize,
    records: Mutex<VecDeque<RequestTrace>>,
    observer: Option<Observer>,
}
/// Clones share a bounded store and runtime enable switch. Records never contain
/// headers, query strings, cookies, bodies, concrete paths or error messages.
#[derive(Clone)]
pub struct RequestTracing(Arc<Store>);
impl std::fmt::Debug for RequestTracing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestTracing")
            .field("enabled", &self.is_enabled())
            .field("capacity", &self.capacity())
            .finish_non_exhaustive()
    }
}
impl Default for RequestTracing {
    fn default() -> Self {
        let store = Self::new(128).expect("valid default trace capacity");
        store.set_enabled(false);
        store
    }
}
impl ComponentConfiguration for RequestTracing {}
impl RequestTracing {
    pub fn new(capacity: usize) -> Result<Self, ConfigurationError> {
        if !(1..=1024).contains(&capacity) {
            return Err(ConfigurationError("trace capacity must be 1..=1024".into()));
        }
        Ok(Self(Arc::new(Store {
            enabled: AtomicBool::new(true),
            capacity,
            records: Mutex::new(VecDeque::new()),
            observer: None,
        })))
    }
    /// Configure before cloning/installing. The observer receives only safe records.
    pub fn observer(
        mut self,
        observer: impl Fn(&RequestTrace) + Send + Sync + 'static,
    ) -> Result<Self, ConfigurationError> {
        let store = Arc::get_mut(&mut self.0)
            .ok_or_else(|| ConfigurationError("configure trace observer before sharing".into()))?;
        store.observer = Some(Arc::new(observer));
        Ok(self)
    }
    pub fn is_enabled(&self) -> bool {
        self.0.enabled.load(Ordering::Relaxed)
    }
    /// Applies to new requests. Already captured requests finish their own trace.
    pub fn set_enabled(&self, enabled: bool) {
        self.0.enabled.store(enabled, Ordering::Relaxed);
    }
    pub fn capacity(&self) -> usize {
        self.0.capacity
    }
    pub fn records(&self) -> Vec<RequestTrace> {
        self.0
            .records
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }
    pub fn clear(&self) {
        self.0
            .records
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
    fn publish(&self, record: RequestTrace) {
        {
            let mut records = self.0.records.lock().unwrap_or_else(|e| e.into_inner());
            if records.len() == self.0.capacity {
                records.pop_front();
            }
            records.push_back(record.clone());
        }
        #[cfg(feature = "tracing")]
        let _ = catch_unwind(AssertUnwindSafe(|| {
            ::tracing::info!(target: "nancyrx::request", request_id = record.id,
            method = %record.method, route = record.route.as_deref().unwrap_or("<unmatched>"),
            status = record.status.unwrap_or(0), outcome = ?record.outcome,
            elapsed_micros = record.elapsed_micros, "request finished");
        }));
        if let Some(observer) = &self.0.observer {
            let _ = catch_unwind(AssertUnwindSafe(|| observer(&record)));
        }
    }
}
struct Progress {
    started: Instant,
    record: RequestTrace,
}
#[derive(Clone)]
pub(crate) struct TraceSession {
    progress: Arc<Mutex<Progress>>,
    store: RequestTracing,
}
pub(crate) struct TraceGuard(Option<TraceSession>);
impl TraceSession {
    pub(crate) fn event(&self, phase: TracePhase, label: Option<String>) {
        let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        if progress.record.events.len() == MAX_EVENTS {
            progress.record.dropped_events = progress.record.dropped_events.saturating_add(1);
            return;
        }
        let elapsed_micros = elapsed(progress.started);
        progress.record.events.push(TraceEvent {
            phase,
            label,
            elapsed_micros,
        });
    }
    fn route(&self, route: &crate::RouteInfo) {
        let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        progress.record.route = Some(bounded(&route.normalized_pattern, 256));
        progress.record.route_name = route.name.as_ref().map(|name| bounded(name, 64));
    }
}
fn elapsed(started: Instant) -> u64 {
    started.elapsed().as_micros().min(u64::MAX as u128) as u64
}
fn bounded(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}
impl TraceGuard {
    pub(crate) fn is_active(&self) -> bool {
        self.0.is_some()
    }
    pub(crate) fn begin<B>(
        request: &mut http::Request<B>,
        environment: &crate::Environment,
    ) -> Self {
        let Some(store) = environment
            .get::<RequestTracing>()
            .filter(|store| store.is_enabled())
        else {
            return Self(None);
        };
        let method = request.method().as_str();
        let method = if [
            "GET", "POST", "PUT", "DELETE", "HEAD", "OPTIONS", "PATCH", "TRACE", "CONNECT",
        ]
        .contains(&method)
        {
            method
        } else {
            "OTHER"
        };
        let session = TraceSession {
            store: store.clone(),
            progress: Arc::new(Mutex::new(Progress {
                started: Instant::now(),
                record: RequestTrace {
                    id: NEXT_REQUEST.fetch_add(1, Ordering::Relaxed),
                    method: method.into(),
                    route: None,
                    route_name: None,
                    status: None,
                    outcome: TraceOutcome::Cancelled,
                    elapsed_micros: 0,
                    events: Vec::new(),
                    dropped_events: 0,
                },
            })),
        };
        session.event(TracePhase::Started, None);
        request.extensions_mut().insert(session.clone());
        Self(Some(session))
    }
    pub(crate) fn response(&self, response: &mut crate::Response) {
        if let Some(session) = &self.0 {
            let id = {
                let mut progress = session.progress.lock().unwrap_or_else(|e| e.into_inner());
                progress.record.status = Some(response.status().as_u16());
                progress.record.id
            };
            response.headers_mut().insert("x-request-id", id.into());
            session.event(TracePhase::ResponseReady, None);
        }
    }
    pub(crate) fn finish(&mut self, outcome: TraceOutcome) {
        let Some(session) = self.0.take() else {
            return;
        };
        session.event(
            if outcome == TraceOutcome::Cancelled {
                TracePhase::Cancelled
            } else {
                TracePhase::Completed
            },
            None,
        );
        let record = {
            let mut progress = session.progress.lock().unwrap_or_else(|e| e.into_inner());
            progress.record.outcome = outcome;
            progress.record.elapsed_micros = elapsed(progress.started);
            progress.record.clone()
        };
        session.store.publish(record);
    }
}
impl Drop for TraceGuard {
    fn drop(&mut self) {
        self.finish(TraceOutcome::Cancelled);
    }
}
pub(crate) fn event(ctx: &Context<'_>, phase: TracePhase) {
    if let Some(session) = ctx.extension::<TraceSession>() {
        session.event(phase, None);
    }
}
pub(crate) fn error(ctx: &Context<'_>, stage: crate::ErrorStage) {
    if let Some(session) = ctx.extension::<TraceSession>() {
        session.event(TracePhase::Error, Some(format!("{stage:?}")));
    }
}
pub(crate) fn route(ctx: &Context<'_>) {
    if let Some(session) = ctx.extension::<TraceSession>() {
        session.route(&ctx.route);
        session.event(TracePhase::RouteMatched, None);
    }
}
impl Context<'_> {
    pub fn trace_id(&self) -> Option<u64> {
        self.extension::<TraceSession>().map(|session| {
            session
                .progress
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .record
                .id
        })
    }
    /// Evaluate a checkpoint lazily. Labels are bounded tokens, never payload logs.
    pub fn trace<F, L>(&self, label: F)
    where
        F: FnOnce() -> L,
        L: AsRef<str>,
    {
        let Some(session) = self.extension::<TraceSession>() else {
            return;
        };
        let Ok(label) = catch_unwind(AssertUnwindSafe(label)) else {
            return;
        };
        let label = label.as_ref();
        if !label.is_empty()
            && label.len() <= 64
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
        {
            session.event(TracePhase::Checkpoint, Some(label.into()));
        }
    }
}
impl Nancy {
    pub fn tracing(mut self, tracing: RequestTracing) -> Self {
        let previous = self
            .environment
            .get::<TraceConfiguration>()
            .cloned()
            .unwrap_or_default();
        self.environment = Arc::new(
            self.environment
                .updated(TraceConfiguration {
                    enabled: tracing.is_enabled(),
                    ..previous
                })
                .updated(tracing),
        );
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}
