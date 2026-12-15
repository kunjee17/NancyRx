use std::sync::Mutex;

use crate::{IntoResponse, Parameters, Response, RouteInfo, StatusCode};
use hyper::{HeaderMap, Method, Request, Uri};
use percent_encoding::percent_decode_str;

/// Metadata and decoded path captures for one matched request.
pub struct Context<'a> {
    /// URI segments decode once before matching. Encoded slashes remain data.
    pub params: Parameters,
    /// Decoded query values; repeated names preserve value order.
    pub query: Parameters,
    /// The selected route template rather than the concrete request path.
    pub route: &'a RouteInfo,
    pub(crate) application_base: &'a str,
    pub(crate) environment: &'a crate::Environment,
    headers: &'a HeaderMap,
    method: &'a Method,
    uri: &'a Uri,
    pub(crate) upstream: &'a http::Extensions,
    extensions: Mutex<http::Extensions>,
    response: Mutex<Option<Response>>,
}

impl<'a> Context<'a> {
    /// Read a decoded capture, or `None` if it is not part of this route.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.get(name)
    }

    /// Read a text header. Absent or non-text header values return `None`.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    /// The original HTTP method.
    pub fn method(&self) -> &Method {
        self.method
    }

    /// The original, encoded request path, without the query string.
    pub fn path(&self) -> &str {
        self.uri.path()
    }

    pub fn raw_query(&self) -> Option<&str> {
        self.uri.query()
    }
    /// The original URI, including scheme and authority when provided upstream.
    pub fn uri(&self) -> &Uri {
        self.uri
    }
    pub fn insert<T: Clone + Send + Sync + 'static>(&self, value: T) -> Option<T> {
        self.extensions.lock().unwrap().insert(value)
    }
    pub fn extension<T: Clone + Send + Sync + 'static>(&self) -> Option<T> {
        self.extensions
            .lock()
            .unwrap()
            .get::<T>()
            .cloned()
            .or_else(|| self.upstream.get::<T>().cloned())
    }
    pub fn remove<T: Send + Sync + 'static>(&self) -> Option<T> {
        self.extensions.lock().unwrap().remove::<T>()
    }
    pub fn set_response(&self, response: impl IntoResponse) {
        *self.response.lock().unwrap() = Some(response.into_response());
    }
    pub fn response_status(&self) -> Option<StatusCode> {
        self.response.lock().unwrap().as_ref().map(Response::status)
    }
    pub(crate) fn take_response(&self) -> Option<Response> {
        self.response.lock().unwrap().take()
    }

    pub(crate) fn for_request<B>(
        request: &'a Request<B>,
        params: Parameters,
        route: &'a RouteInfo,
        defaults: &Parameters,
        application_base: &'a str,
        environment: &'a crate::Environment,
    ) -> Result<Self, ()> {
        let captures = params.overlay(defaults);

        Ok(Self {
            params: captures,
            query: Parameters::from_query(request.uri().query().unwrap_or_default())?,
            route,
            application_base,
            environment,
            headers: request.headers(),
            method: request.method(),
            uri: request.uri(),
            upstream: request.extensions(),
            extensions: Mutex::new(http::Extensions::new()),
            response: Mutex::new(None),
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
