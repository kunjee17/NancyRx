use crate::{Browser, BrowserError, BrowserResponse, Response};
use cookie_store::CookieStore;
use http::{HeaderMap, Method, Request, header};
use hyper::body::Bytes;
use std::sync::{Arc, Mutex};
use tower::Service;
use url::Url;

#[derive(Clone)]
pub(crate) struct Options {
    jar: Option<Arc<Mutex<CookieStore>>>,
    redirects: usize,
    external_redirects: bool,
    inspect: bool,
    max_response_bytes: usize,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            jar: None,
            redirects: 0,
            external_redirects: false,
            inspect: false,
            max_response_bytes: 4 * 1024 * 1024,
        }
    }
}
impl<S> Browser<S> {
    /// Cloned browsers share this jar. Independently constructed browsers do not.
    pub fn with_cookies(mut self) -> Self {
        self.options.jar = Some(Arc::new(Mutex::new(CookieStore::new())));
        self
    }
    pub fn clear_cookies(&self) {
        if let Some(jar) = &self.options.jar {
            jar.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }
    pub fn follow_redirects(mut self, limit: usize) -> Result<Self, crate::ConfigurationError> {
        if !(1..=32).contains(&limit) {
            return Err(crate::ConfigurationError(
                "redirect limit must be 1..=32".into(),
            ));
        }
        self.options.redirects = limit;
        Ok(self)
    }
    /// Requests remain in-memory; cross-origin hops strip credentials.
    pub fn allow_external_redirects(mut self) -> Self {
        self.options.external_redirects = true;
        self
    }
    pub fn inspect(mut self) -> Self {
        self.options.inspect = true;
        self
    }
    pub fn origin(mut self, origin: &str) -> Result<Self, crate::ConfigurationError> {
        let url = Url::parse(origin)
            .map_err(|_| crate::ConfigurationError("invalid browser origin".into()))?;
        if !valid_url(&url)
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(crate::ConfigurationError("invalid browser origin".into()));
        }
        self.origin = url.origin().ascii_serialization();
        Ok(self)
    }
    pub fn response_limit(mut self, limit: usize) -> Result<Self, crate::ConfigurationError> {
        if !(1..=64 * 1024 * 1024).contains(&limit) {
            return Err(crate::ConfigurationError(
                "invalid browser response limit".into(),
            ));
        }
        self.options.max_response_bytes = limit;
        Ok(self)
    }
}
fn valid_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}
fn store_cookies(options: &Options, url: &Url, headers: &HeaderMap) -> Result<(), &'static str> {
    let Some(jar) = &options.jar else {
        return Ok(());
    };
    let values: Vec<_> = headers.get_all(header::SET_COOKIE).iter().collect();
    if values.len() > 64 {
        return Err("too many response cookies");
    }
    let mut store = jar.lock().unwrap_or_else(|e| e.into_inner());
    let cookies = store
        .iter_unexpired()
        .cloned()
        .map(Ok::<_, std::convert::Infallible>);
    let mut candidate =
        CookieStore::from_cookies(cookies, false).expect("infallible cookie copies");
    for value in values {
        let Ok(value) = value.to_str() else {
            continue;
        };
        if value.len() > 4096 {
            return Err("response cookie size limit exceeded");
        }
        let Ok(cookie) = cookie::Cookie::parse(value) else {
            continue;
        };
        if let Some(domain) = cookie.domain() {
            let domain = domain.trim_start_matches('.').to_ascii_lowercase();
            if psl::domain(domain.as_bytes()).is_none() {
                continue;
            }
        }
        if cookie.name().starts_with("__Secure-")
            && (cookie.secure() != Some(true) || url.scheme() != "https")
        {
            continue;
        }
        if cookie.name().starts_with("__Host-")
            && (cookie.secure() != Some(true)
                || url.scheme() != "https"
                || cookie.domain().is_some()
                || cookie.path() != Some("/"))
        {
            continue;
        }
        let _ = candidate.parse(value, url);
        if candidate.iter_unexpired().count() > 256 {
            return Err("cookie jar capacity exceeded");
        }
    }
    *store = candidate;
    Ok(())
}
fn request_cookies(
    options: &Options,
    url: &Url,
    headers: &mut HeaderMap,
) -> Result<(), &'static str> {
    if headers.contains_key(header::COOKIE) {
        return Ok(());
    }
    if let Some(jar) = &options.jar {
        let store = jar.lock().unwrap_or_else(|e| e.into_inner());
        let cookies = store
            .get_request_values(url)
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        if !cookies.is_empty() {
            headers.insert(
                header::COOKIE,
                cookies.parse().map_err(|_| "invalid stored cookie")?,
            );
        }
    }
    Ok(())
}
pub(crate) async fn send<S>(
    service: &S,
    options: &Options,
    mut request: Request<Bytes>,
) -> Result<BrowserResponse, BrowserError<S::Error>>
where
    S: Service<Request<Bytes>, Response = Response> + Clone,
{
    let mut redirects = 0;
    loop {
        let current = Url::parse(&request.uri().to_string())
            .map_err(|_| BrowserError::Input("invalid request URL"))?;
        request_cookies(options, &current, request.headers_mut()).map_err(BrowserError::Input)?;
        if current.scheme() == "https" {
            request
                .extensions_mut()
                .insert(crate::TransportSecurity::Tls);
        }
        let probe = options.inspect.then(crate::testing::Probe::default);
        if let Some(probe) = &probe {
            request.extensions_mut().insert(probe.clone());
        }
        let mut response =
            crate::browser::single(service, request.clone(), options.max_response_bytes).await?;
        if let Some(probe) = probe {
            response.extensions.insert(probe.take());
        }
        store_cookies(options, &current, &response.headers).map_err(BrowserError::Input)?;
        if options.redirects == 0 || ![301, 302, 303, 307, 308].contains(&response.status.as_u16())
        {
            return Ok(response);
        }
        let Some(location) = response.headers.get(header::LOCATION) else {
            return Ok(response);
        };
        if redirects == options.redirects {
            return Err(BrowserError::Input("redirect limit exceeded"));
        }
        let location = location
            .to_str()
            .map_err(|_| BrowserError::Input("invalid redirect location"))?;
        let mut next = current
            .join(location)
            .map_err(|_| BrowserError::Input("invalid redirect location"))?;
        if !valid_url(&next) {
            return Err(BrowserError::Input("unsupported redirect URL"));
        }
        next.set_fragment(None);
        if current.origin() != next.origin() {
            if !options.external_redirects {
                return Err(BrowserError::Input("cross-origin redirect denied"));
            }
            for name in [
                header::AUTHORIZATION,
                header::PROXY_AUTHORIZATION,
                header::HOST,
            ] {
                request.headers_mut().remove(name);
            }
        }
        if (response.status.as_u16() == 303 && request.method() != Method::HEAD)
            || ([301, 302].contains(&response.status.as_u16()) && request.method() == Method::POST)
        {
            *request.method_mut() = Method::GET;
            *request.body_mut() = Bytes::new();
            for name in [
                header::CONTENT_TYPE,
                header::CONTENT_LENGTH,
                header::TRANSFER_ENCODING,
            ] {
                request.headers_mut().remove(name);
            }
        }
        request.headers_mut().remove(header::COOKIE);
        if current.scheme() == "https" && next.scheme() == "http" {
            request
                .extensions_mut()
                .remove::<crate::TransportSecurity>();
        }
        *request.uri_mut() = next
            .as_str()
            .parse()
            .map_err(|_| BrowserError::Input("invalid redirect URI"))?;
        redirects += 1;
    }
}
