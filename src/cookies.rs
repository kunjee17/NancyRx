use crate::{Context, SecurityError};
use cookie::Cookie;
use http::{HeaderValue, header::SET_COOKIE};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

pub use cookie::SameSite;

/// Attributes shared by a cookie and its deletion response.
#[derive(Clone, Debug)]
pub struct CookieSettings {
    pub name: String,
    pub path: String,
    pub domain: Option<String>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    pub partitioned: bool,
    /// Absolute UTC expiration in Unix seconds. Max-Age takes browser precedence.
    pub expires: Option<i64>,
}
impl CookieSettings {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            path: "/".into(),
            domain: None,
            secure: true,
            http_only: true,
            same_site: SameSite::Lax,
            partitioned: false,
            expires: None,
        }
    }
    pub fn validate(&self) -> Result<(), SecurityError> {
        let valid_name = !self.name.is_empty()
            && self.name.len() <= 128
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
        let valid_path = self.path.starts_with('/')
            && self.path.len() <= 1024
            && !self.path.bytes().any(|b| b.is_ascii_control() || b == b';');
        let valid_domain = self.domain.as_ref().is_none_or(|domain| {
            !domain.is_empty()
                && domain.len() <= 253
                && domain
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        });
        let valid_prefix = (!self.name.starts_with("__Secure-") || self.secure)
            && (!self.name.starts_with("__Host-")
                || (self.secure && self.path == "/" && self.domain.is_none()));
        if !valid_name
            || !valid_path
            || !valid_domain
            || !valid_prefix
            || ((!self.secure) && (self.same_site == SameSite::None || self.partitioned))
        {
            return Err(SecurityError("invalid cookie settings"));
        }
        Ok(())
    }
    pub fn header(&self, value: &str, lifetime: Option<u64>) -> Result<HeaderValue, SecurityError> {
        self.validate()?;
        if value.len() > 3800 || value.chars().any(char::is_control) {
            return Err(SecurityError("invalid cookie value"));
        }
        let mut builder = Cookie::build((self.name.clone(), value.to_owned()))
            .path(self.path.clone())
            .secure(self.secure)
            .http_only(self.http_only)
            .same_site(self.same_site)
            .partitioned(self.partitioned);
        if let Some(domain) = &self.domain {
            builder = builder.domain(domain.clone());
        }
        if let Some(seconds) = lifetime {
            let seconds =
                i64::try_from(seconds).map_err(|_| SecurityError("invalid cookie lifetime"))?;
            builder = builder.max_age(cookie::time::Duration::seconds(seconds));
        }
        if let Some(expires) = self.expires {
            builder = builder.expires(
                cookie::time::OffsetDateTime::from_unix_timestamp(expires)
                    .map_err(|_| SecurityError("invalid cookie expiration"))?,
            );
        }
        let header = builder.build().encoded().to_string();
        if header.len() > 4096 {
            return Err(SecurityError("cookie header too large"));
        }
        HeaderValue::from_str(&header).map_err(|_| SecurityError("invalid cookie header"))
    }
    pub fn deletion(&self) -> Result<HeaderValue, SecurityError> {
        let mut removal = self.clone();
        removal.expires = Some(0);
        removal.header("", Some(0))
    }
}

#[derive(Clone, Default)]
pub struct RequestCookies(Arc<BTreeMap<String, String>>);
impl RequestCookies {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
    fn parse(ctx: &Context<'_>) -> Result<Self, SecurityError> {
        let mut cookies = BTreeMap::new();
        let mut size = 0;
        for header in ctx.headers().get_all(http::header::COOKIE) {
            size += header.as_bytes().len();
            if size > 16384 {
                return Err(SecurityError("cookie headers too large"));
            }
            let header = header
                .to_str()
                .map_err(|_| SecurityError("invalid cookie header"))?;
            for item in Cookie::split_parse_encoded(header) {
                let item = item.map_err(|_| SecurityError("invalid cookie header"))?;
                CookieSettings::new(item.name()).validate()?;
                if item.value().chars().any(char::is_control)
                    || cookies.len() >= 64
                    || cookies
                        .insert(item.name().into(), item.value().into())
                        .is_some()
                {
                    return Err(SecurityError("invalid or duplicate cookie"));
                }
            }
        }
        Ok(Self(Arc::new(cookies)))
    }
}
impl std::fmt::Debug for RequestCookies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestCookies")
            .field("count", &self.0.len())
            .finish_non_exhaustive()
    }
}
#[derive(Clone, Default)]
struct PendingCookies(Arc<Mutex<Vec<HeaderValue>>>);
impl Context<'_> {
    pub fn cookies(&self) -> Result<RequestCookies, SecurityError> {
        if let Some(cached) = self.extension::<Result<RequestCookies, SecurityError>>() {
            return cached;
        }
        let parsed = RequestCookies::parse(self);
        self.insert(parsed.clone());
        parsed
    }
    pub fn cookie(&self, name: &str) -> Result<Option<String>, SecurityError> {
        Ok(self.cookies()?.get(name).map(str::to_owned))
    }
    pub fn set_cookie(
        &self,
        settings: &CookieSettings,
        value: &str,
        lifetime: Option<u64>,
    ) -> Result<(), SecurityError> {
        queue(self, settings.header(value, lifetime)?)
    }
    pub fn delete_cookie(&self, settings: &CookieSettings) -> Result<(), SecurityError> {
        queue(self, settings.deletion()?)
    }
}
fn queue(ctx: &Context<'_>, header: HeaderValue) -> Result<(), SecurityError> {
    crate::security::mark_private(ctx);
    let pending = ctx.extension::<PendingCookies>().unwrap_or_else(|| {
        let pending = PendingCookies::default();
        ctx.insert(pending.clone());
        pending
    });
    let mut values = pending.0.lock().unwrap_or_else(|e| e.into_inner());
    if values.len() >= 32 {
        return Err(SecurityError("too many response cookies"));
    }
    values.push(header);
    Ok(())
}
pub(crate) fn finish(ctx: &Context<'_>, response: &mut crate::Response) {
    if let Some(pending) = ctx.extension::<PendingCookies>() {
        let mut values = pending.0.lock().unwrap_or_else(|e| e.into_inner());
        if !response.status().is_server_error() {
            for value in values.drain(..) {
                response.headers_mut().append(SET_COOKIE, value);
            }
        } else {
            values.clear();
        }
    }
}
