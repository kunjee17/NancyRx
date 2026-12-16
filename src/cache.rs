use crate::{Context, IntoResponse, Method, RequestError, Response, StatusCode};
use std::time::{SystemTime, UNIX_EPOCH};
#[doc = include_str!("../docs/caching.md")]
#[derive(Clone, Default)]
pub struct CachePolicy {
    etag: Option<String>,
    modified: Option<SystemTime>,
    control: Option<String>,
}
impl CachePolicy {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn etag(mut self, etag: &str) -> Result<Self, RequestError> {
        let tag = etag.strip_prefix("W/").unwrap_or(etag);
        if tag.len() < 2
            || !tag.starts_with('"')
            || !tag.ends_with('"')
            || !tag[1..tag.len() - 1]
                .bytes()
                .all(|b| b == 0x21 || (0x23..=0x7e).contains(&b))
        {
            return Err(crate::formatters::failure("invalid_etag"));
        }
        self.etag = Some(etag.into());
        Ok(self)
    }
    pub fn last_modified(mut self, time: SystemTime) -> Result<Self, RequestError> {
        if time
            .duration_since(UNIX_EPOCH)
            .map_or(true, |d| d.as_secs() >= 253402300800)
        {
            return Err(crate::formatters::failure("invalid_http_date"));
        }
        self.modified = Some(time);
        Ok(self)
    }
    pub fn cache_control(mut self, value: &str) -> Result<Self, RequestError> {
        value
            .parse::<http::HeaderValue>()
            .map_err(|_| crate::formatters::failure("invalid_cache_control"))?;
        self.control = Some(value.into());
        Ok(self)
    }
    pub fn apply(&self, ctx: &Context<'_>, mut response: Response) -> Response {
        if let Some(etag) = &self.etag {
            response
                .headers_mut()
                .insert(http::header::ETAG, etag.parse().unwrap());
        }
        if let Some(modified) = self.modified {
            response.headers_mut().insert(
                http::header::LAST_MODIFIED,
                httpdate::fmt_http_date(modified).parse().unwrap(),
            );
        }
        if let Some(control) = &self.control {
            response
                .headers_mut()
                .insert(http::header::CACHE_CONTROL, control.parse().unwrap());
        }
        if [Method::GET, Method::HEAD].contains(ctx.method())
            && response.status() == StatusCode::OK
            && !response.headers().contains_key(http::header::SET_COOKIE)
            && self.not_modified(ctx)
        {
            *response.status_mut() = StatusCode::NOT_MODIFIED;
            *response.body_mut() = crate::Body::new(hyper::body::Bytes::new());
            response
                .headers_mut()
                .remove(http::header::TRANSFER_ENCODING);
        }
        response
    }
    pub fn not_modified(&self, ctx: &Context<'_>) -> bool {
        if crate::security::is_private(ctx) {
            return false;
        }
        if let Some(value) = ctx.header("if-none-match") {
            return self.etag.as_ref().is_some_and(|etag| {
                value.split(',').any(|v| {
                    v.trim() == "*"
                        || v.trim().strip_prefix("W/").unwrap_or(v.trim())
                            == etag.strip_prefix("W/").unwrap_or(etag)
                })
            });
        }
        match (
            ctx.header("if-modified-since")
                .and_then(|date| httpdate::parse_http_date(date).ok()),
            self.modified,
        ) {
            (Some(request), Some(modified)) => modified
                .duration_since(UNIX_EPOCH)
                .ok()
                .zip(request.duration_since(UNIX_EPOCH).ok())
                .is_some_and(|(a, b)| a.as_secs() <= b.as_secs()),
            _ => false,
        }
    }
}

#[derive(Clone)]
pub(crate) struct JsonEligible;
#[derive(Clone, Debug)]
pub struct JsonpConfiguration {
    pub enabled: bool,
    pub parameter: String,
    pub max_bytes: usize,
}
impl Default for JsonpConfiguration {
    fn default() -> Self {
        Self {
            enabled: false,
            parameter: "callback".into(),
            max_bytes: 1024 * 1024,
        }
    }
}
impl crate::ComponentConfiguration for JsonpConfiguration {
    fn validate(&self) -> Result<(), crate::ConfigurationError> {
        if self.parameter.is_empty() || self.max_bytes == 0 {
            Err(crate::ConfigurationError(
                "invalid JSONP configuration".into(),
            ))
        } else {
            Ok(())
        }
    }
}
impl crate::Nancy {
    pub fn jsonp(mut self, enabled: bool) -> Self {
        self.environment = std::sync::Arc::new(self.environment.updated(JsonpConfiguration {
            enabled,
            ..Default::default()
        }));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}
fn callback(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.split('.').all(|part| {
            !["__proto__", "prototype", "constructor"].contains(&part)
                && part.bytes().enumerate().all(|(i, b)| {
                    b.is_ascii_alphabetic()
                        || b == b'_'
                        || b == b'$'
                        || (i > 0 && b.is_ascii_digit())
                })
                && !part.is_empty()
        })
}
pub(crate) async fn jsonp(ctx: &Context<'_>, response: Response) -> Result<Response, RequestError> {
    let config = ctx
        .environment()
        .get::<JsonpConfiguration>()
        .cloned()
        .unwrap_or_default();
    if crate::security::is_private(ctx)
        || response.headers().contains_key(http::header::SET_COOKIE)
        || !config.enabled
        || ctx.method() != Method::GET
        || !response.status().is_success()
        || response.extensions().get::<JsonEligible>().is_none()
        || !response
            .headers()
            .get(http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| {
                ct.split(';')
                    .next()
                    .is_some_and(|m| m == "application/json" || m.ends_with("+json"))
            })
    {
        return Ok(response);
    }
    let Some(name) = ctx.query.get(&config.parameter) else {
        return Ok(response);
    };
    if !callback(name) || ctx.query.values(&config.parameter).len() != 1 {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    }
    let response = crate::materialize(response, config.max_bytes)
        .await
        .map_err(|_| crate::formatters::failure("jsonp_materialization_failed"))?;
    use http_body_util::BodyExt;
    let (mut parts, body) = response.into_parts();
    let bytes = body
        .collect()
        .await
        .map_err(|_| crate::formatters::failure("jsonp_materialization_failed"))?
        .to_bytes();
    let mut output = Vec::with_capacity(name.len() + bytes.len() + 3);
    output.extend_from_slice(name.as_bytes());
    output.push(b'(');
    output.extend_from_slice(&bytes);
    output.extend_from_slice(b");");
    parts.headers.insert(
        http::header::CONTENT_TYPE,
        "application/javascript; charset=utf-8".parse().unwrap(),
    );
    parts
        .headers
        .insert(http::header::CONTENT_LENGTH, output.len().into());
    parts
        .headers
        .insert(http::header::CACHE_CONTROL, "no-store".parse().unwrap());
    parts
        .headers
        .insert("x-content-type-options", "nosniff".parse().unwrap());
    parts.headers.remove(http::header::ETAG);
    parts.headers.remove(http::header::LAST_MODIFIED);
    Ok(Response::from_parts(parts, crate::Body::new(output.into())))
}
