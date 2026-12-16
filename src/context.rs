use crate::{Environment, IntoResponse, Parameters, Response, RouteInfo, StatusCode};
use hyper::{HeaderMap, Method, Request, Uri};
use percent_encoding::percent_decode_str;
use std::{
    marker::PhantomData,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU16, Ordering},
    },
};

#[derive(Clone, Default)]
pub(crate) struct ContextState {
    extensions: Arc<Mutex<http::Extensions>>,
    response: Arc<Mutex<Option<Response>>>,
    status: Arc<AtomicU16>,
}
impl ContextState {
    pub fn fork(&self) -> Self {
        Self {
            extensions: Arc::new(Mutex::new(
                self.extensions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
            )),
            ..Self::default()
        }
    }
}
/// Owned request metadata; the lifetime parameter preserves existing handler annotations.
#[derive(Clone)]
pub struct Context<'a> {
    pub params: Parameters,
    pub query: Parameters,
    pub route: Arc<RouteInfo>,
    pub(crate) application_base: String,
    pub(crate) environment: Arc<Environment>,
    body: hyper::body::Bytes,
    headers: HeaderMap,
    method: Method,
    uri: Uri,
    version: http::Version,
    pub(crate) upstream: http::Extensions,
    state: ContextState,
    marker: PhantomData<&'a ()>,
}
impl Context<'_> {
    pub(crate) fn owned(&self) -> Context<'static> {
        Context {
            params: self.params.clone(),
            query: self.query.clone(),
            route: self.route.clone(),
            application_base: self.application_base.clone(),
            environment: self.environment.clone(),
            body: self.body.clone(),
            headers: self.headers.clone(),
            method: self.method.clone(),
            uri: self.uri.clone(),
            version: self.version,
            upstream: self.upstream.clone(),
            state: self.state.clone(),
            marker: PhantomData,
        }
    }
    pub fn body(&self) -> &hyper::body::Bytes {
        &self.body
    }
    pub(crate) fn request(&self) -> Request<hyper::body::Bytes> {
        let mut request = Request::new(self.body.clone());
        *request.method_mut() = self.method.clone();
        *request.uri_mut() = self.uri.clone();
        *request.version_mut() = self.version;
        *request.headers_mut() = self.headers.clone();
        *request.extensions_mut() = self.upstream.clone();
        request
    }
    pub(crate) fn refresh(&mut self, request: &Request<hyper::body::Bytes>) -> Result<(), ()> {
        self.body = request.body().clone();
        self.headers = request.headers().clone();
        self.method = request.method().clone();
        self.uri = request.uri().clone();
        self.version = request.version();
        self.query = Parameters::from_query(request.uri().query().unwrap_or_default())?;
        self.upstream = request.extensions().clone();
        Ok(())
    }
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.get(name)
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }
    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }
    pub fn method(&self) -> &Method {
        &self.method
    }
    pub fn path(&self) -> &str {
        self.uri.path()
    }
    pub fn raw_query(&self) -> Option<&str> {
        self.uri.query()
    }
    pub fn uri(&self) -> &Uri {
        &self.uri
    }
    pub fn version(&self) -> http::Version {
        self.version
    }
    pub fn resolved_route(&self) -> Option<&RouteInfo> {
        (self.route.id.value() != 0).then_some(self.route.as_ref())
    }
    pub fn insert<T: Clone + Send + Sync + 'static>(&self, value: T) -> Option<T> {
        self.state
            .extensions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(value)
    }
    pub fn extension<T: Clone + Send + Sync + 'static>(&self) -> Option<T> {
        self.state
            .extensions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get::<T>()
            .cloned()
            .or_else(|| self.upstream.get::<T>().cloned())
    }
    pub fn remove<T: Send + Sync + 'static>(&self) -> Option<T> {
        self.state
            .extensions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove::<T>()
    }
    pub fn set_response(&self, response: impl IntoResponse) {
        *self
            .state
            .response
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(response.into_response());
    }
    pub fn response_status(&self) -> Option<StatusCode> {
        self.state
            .response
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(Response::status)
            .or_else(|| StatusCode::from_u16(self.state.status.load(Ordering::Relaxed)).ok())
    }
    pub(crate) fn take_response(&self) -> Option<Response> {
        self.state
            .response
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
    pub(crate) fn request_identity(&self) -> usize {
        Arc::as_ptr(&self.state.extensions) as usize
    }
    pub(crate) fn state(&self) -> ContextState {
        self.state.clone()
    }
    pub(crate) fn use_state(&mut self, state: ContextState) {
        self.state = state;
    }
    pub(crate) fn mark_response(&self, response: &Response) {
        self.state
            .status
            .store(response.status().as_u16(), Ordering::Relaxed);
    }
}
impl Context<'static> {
    pub(crate) fn for_request(
        request: &Request<hyper::body::Bytes>,
        params: Parameters,
        route: &RouteInfo,
        defaults: &Parameters,
        application_base: &str,
        environment: &Arc<Environment>,
    ) -> Result<Self, ()> {
        Ok(Self {
            params: params.overlay(defaults),
            query: Parameters::from_query(request.uri().query().unwrap_or_default())?,
            route: Arc::new(route.clone()),
            application_base: application_base.into(),
            environment: environment.clone(),
            body: request.body().clone(),
            headers: request.headers().clone(),
            method: request.method().clone(),
            uri: request.uri().clone(),
            version: request.version(),
            upstream: request.extensions().clone(),
            state: ContextState::default(),
            marker: PhantomData,
        })
    }
}
pub(crate) fn decode_component(value: &str) -> Result<String, ()> {
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            for _ in 0..2 {
                if !bytes.next().is_some_and(|digit| digit.is_ascii_hexdigit()) {
                    return Err(());
                }
            }
        }
    }
    percent_decode_str(value)
        .decode_utf8()
        .map(|value| value.into_owned())
        .map_err(|_| ())
}
