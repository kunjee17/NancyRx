//! An in-memory client over the public Tower application boundary.
use crate::{Response, StatusCode, encode_component};
use http::{Extensions, HeaderMap, Method, Request};
use http_body_util::BodyExt;
use hyper::body::Bytes;
use tower::{Service, ServiceExt};

#[doc = include_str!("../docs/testing.md")]
#[derive(Clone)]
pub struct Browser<S> {
    service: S,
    overrides: Extensions,
    pub(crate) headers: HeaderMap,
    pub(crate) origin: String,
    #[cfg(feature = "testing")]
    pub(crate) options: crate::browser_flow::Options,
}
impl<S> Browser<S> {
    pub fn new(service: S) -> Self {
        Self {
            service,
            overrides: Extensions::new(),
            headers: HeaderMap::new(),
            origin: "http://localhost".into(),
            #[cfg(feature = "testing")]
            options: crate::browser_flow::Options::default(),
        }
    }
    /// Inject a typed dependency through ordinary request extensions.
    pub fn override_dependency<T: Clone + Send + Sync + 'static>(mut self, value: T) -> Self {
        self.overrides.insert(value);
        self
    }
    #[cfg(feature = "testing")]
    pub fn fixture(mut self, fixture: &crate::testing::BrowserFixture) -> Self {
        self.overrides.extend(fixture.extensions.clone());
        self.headers.extend(fixture.headers.clone());
        if let Some(origin) = &fixture.origin {
            self.origin = origin.clone();
        }
        self
    }
    pub fn request(&self, method: Method, path: &str) -> BrowserRequest<'_, S> {
        BrowserRequest {
            browser: self,
            builder: Request::builder().method(method),
            path: path.into(),
            queries: Vec::new(),
            cookies: Vec::new(),
            secure: self.origin.starts_with("https://"),
            body: Bytes::new(),
            invalid: None,
        }
    }
    pub fn get(&self, path: &str) -> BrowserRequest<'_, S> {
        self.request(Method::GET, path)
    }
}

pub struct BrowserRequest<'a, S> {
    browser: &'a Browser<S>,
    builder: http::request::Builder,
    path: String,
    queries: Vec<String>,
    cookies: Vec<String>,
    secure: bool,
    body: Bytes,
    invalid: Option<&'static str>,
}
impl<S> BrowserRequest<'_, S> {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.builder = self.builder.header(name, value);
        self
    }
    pub fn query(mut self, name: &str, value: &str) -> Self {
        self.queries.push(format!(
            "{}={}",
            encode_component(name),
            encode_component(value)
        ));
        self
    }
    pub fn cookie(mut self, name: &str, value: &str) -> Self {
        if name.is_empty()
            || name
                .bytes()
                .any(|b| !b.is_ascii_alphanumeric() && !b"_-".contains(&b))
            || value
                .bytes()
                .any(|b| !(33..127).contains(&b) || b";\"\\,".contains(&b))
        {
            self.invalid = Some("invalid cookie");
        }
        self.cookies.push(format!("{name}={value}"));
        self
    }
    pub fn secure(mut self) -> Self {
        self.secure = true;
        self
    }
    pub fn body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = body.into();
        self
    }
    pub fn extension<T: Clone + Send + Sync + 'static>(mut self, value: T) -> Self {
        self.builder = self.builder.extension(value);
        self
    }

    pub async fn send(self) -> Result<BrowserResponse, BrowserError<S::Error>>
    where
        S: Service<Request<Bytes>, Response = Response> + Clone,
    {
        if let Some(error) = self.invalid {
            return Err(BrowserError::Input(error));
        }
        if !self.path.starts_with('/') || self.path.starts_with("//") || self.path.contains('#') {
            return Err(BrowserError::Input("use an origin-relative path"));
        }
        let mut path = self.path;
        for query in self.queries {
            path.push(if path.contains('?') { '&' } else { '?' });
            path.push_str(&query);
        }
        let scheme = if self.secure { "https" } else { "http" };
        let authority = self
            .browser
            .origin
            .split_once("://")
            .map(|(_, host)| host)
            .unwrap_or("localhost");
        let mut builder = self.builder.uri(format!("{scheme}://{authority}{path}"));
        if !self.cookies.is_empty() {
            builder = builder.header("cookie", self.cookies.join("; "));
        }
        let mut request = builder.body(self.body).map_err(BrowserError::Build)?;
        let mut headers = self.browser.headers.clone();
        headers.extend(std::mem::take(request.headers_mut()));
        *request.headers_mut() = headers;
        let mut extensions = self.browser.overrides.clone();
        extensions.extend(std::mem::take(request.extensions_mut()));
        *request.extensions_mut() = extensions;
        if self.secure {
            request
                .extensions_mut()
                .insert(crate::TransportSecurity::Tls);
        }
        #[cfg(feature = "testing")]
        {
            crate::browser_flow::send(&self.browser.service, &self.browser.options, request).await
        }
        #[cfg(not(feature = "testing"))]
        {
            single(&self.browser.service, request, usize::MAX).await
        }
    }
}

pub(crate) async fn single<S>(
    service: &S,
    request: Request<Bytes>,
    limit: usize,
) -> Result<BrowserResponse, BrowserError<S::Error>>
where
    S: Service<Request<Bytes>, Response = Response> + Clone,
{
    let response = service
        .clone()
        .oneshot(request)
        .await
        .map_err(BrowserError::Service)?;
    let (parts, body) = response.into_parts();
    let body = http_body_util::Limited::new(body, limit)
        .collect()
        .await
        .map_err(BrowserError::Body)?
        .to_bytes();
    Ok(BrowserResponse {
        status: parts.status,
        headers: parts.headers,
        body,
        extensions: parts.extensions,
    })
}

#[derive(Debug)]
pub enum BrowserError<E> {
    Input(&'static str),
    Build(http::Error),
    Body(crate::BodyError),
    Service(E),
}
impl<E: std::fmt::Display> std::fmt::Display for BrowserError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(error) => f.write_str(error),
            Self::Body(error) => write!(f, "response body: {error}"),
            Self::Build(error) => write!(f, "request: {error}"),
            Self::Service(error) => write!(f, "service: {error}"),
        }
    }
}
impl<E: std::error::Error + 'static> std::error::Error for BrowserError<E> {}

#[derive(Debug)]
pub struct BrowserResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
    pub extensions: Extensions,
}
impl BrowserResponse {
    pub fn new(status: StatusCode, headers: HeaderMap, body: Bytes) -> Self {
        Self {
            status,
            headers,
            body,
            extensions: Extensions::new(),
        }
    }
    pub fn text(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.body)
    }
    pub fn assert_status(&self, status: StatusCode) -> &Self {
        assert_eq!(self.status, status);
        self
    }
    pub fn assert_body(&self, expected: impl AsRef<[u8]>) -> &Self {
        assert_eq!(self.body.as_ref(), expected.as_ref());
        self
    }
    pub fn assert_header(&self, name: &str, value: &str) -> &Self {
        assert_eq!(
            self.headers.get(name).expect("missing response header"),
            value
        );
        self
    }
}
