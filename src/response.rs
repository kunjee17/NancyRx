//! Buffered response construction with validated HTTP metadata.
use crate::{Body, IntoResponse, Response, StatusCode};
use hyper::body::Bytes;

impl IntoResponse for () {
    fn into_response(self) -> Response {
        StatusCode::OK.into_response()
    }
}
impl IntoResponse for Bytes {
    fn into_response(self) -> Response {
        let mut response = Response::new(Body::new(self));
        response.headers_mut().insert(
            http::header::CONTENT_TYPE,
            http::HeaderValue::from_static("application/octet-stream"),
        );
        response
    }
}
impl IntoResponse for Vec<u8> {
    fn into_response(self) -> Response {
        Bytes::from(self).into_response()
    }
}
impl<R: IntoResponse, E: std::fmt::Display + 'static> IntoResponse for Result<R, E> {
    fn into_response(self) -> Response {
        match self {
            Ok(value) => value.into_response(),
            Err(error) => {
                if let Some(response) = framework_failure(&error) {
                    return response;
                }
                crate::pipeline::error_response(crate::RequestError::new(
                    crate::ErrorStage::Handler,
                    error.to_string(),
                ))
            }
        }
    }
}

pub(crate) fn framework_failure(value: &dyn std::any::Any) -> Option<Response> {
    if let Some(error) = value.downcast_ref::<crate::SecurityError>() {
        return Some(error.clone().into_response());
    }
    if let Some(error) = value.downcast_ref::<crate::ModelError>() {
        return Some(error.clone().into_response());
    }
    if let Some(error) = value.downcast_ref::<crate::ValidationFailure>() {
        return Some(error.clone().into_response());
    }
    if let Some(error) = value.downcast_ref::<crate::BindingError>() {
        return Some(error.clone().into_response());
    }
    value
        .downcast_ref::<crate::RequestError>()
        .map(|error| error.clone().response())
}

/// Customize a converted body. Headers append, so repeated Set-Cookie is retained.
pub struct ResponseBuilder {
    builder: http::response::Builder,
    body: Body,
}
pub fn response(value: impl IntoResponse) -> ResponseBuilder {
    let (parts, body) = value.into_response().into_parts();
    let mut builder = http::Response::builder()
        .status(parts.status)
        .version(parts.version);
    *builder.headers_mut().unwrap() = parts.headers;
    *builder.extensions_mut().unwrap() = parts.extensions;
    ResponseBuilder { builder, body }
}
impl ResponseBuilder {
    pub fn cookie(
        self,
        settings: &crate::CookieSettings,
        value: &str,
        lifetime: Option<u64>,
    ) -> Result<Self, crate::SecurityError> {
        let header = settings.header(value, lifetime)?;
        Ok(self.header(
            "set-cookie",
            header
                .to_str()
                .map_err(|_| crate::SecurityError("invalid cookie header"))?,
        ))
    }
    pub fn status(mut self, status: u16) -> Self {
        self.builder = self.builder.status(status);
        self
    }
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.builder = self.builder.header(name, value);
        self
    }
    /// Replace the content type instead of appending a second value.
    pub fn content_type(mut self, value: &str) -> Self {
        if let Some(headers) = self.builder.headers_mut() {
            headers.remove(http::header::CONTENT_TYPE);
        }
        self.header("content-type", value)
    }
    pub fn build(self) -> Result<Response, http::Error> {
        self.builder.body(self.body).map(finalize)
    }
}

pub(crate) fn finalize(mut response: Response) -> Response {
    let status = response.status();
    if status.is_informational()
        || [
            StatusCode::NO_CONTENT,
            StatusCode::RESET_CONTENT,
            StatusCode::NOT_MODIFIED,
        ]
        .contains(&status)
    {
        *response.body_mut() = Body::new(Bytes::new());
        response
            .headers_mut()
            .remove(http::header::TRANSFER_ENCODING);
        if status != StatusCode::NOT_MODIFIED {
            response.headers_mut().remove(http::header::CONTENT_LENGTH);
        }
        if status == StatusCode::RESET_CONTENT {
            response.headers_mut().insert(
                http::header::CONTENT_LENGTH,
                http::HeaderValue::from_static("0"),
            );
        }
    }
    response
}

pub(crate) fn head(mut response: Response) -> Response {
    use hyper::body::Body as _;
    let status = response.status();
    if !status.is_informational()
        && status != StatusCode::NO_CONTENT
        && status != StatusCode::NOT_MODIFIED
        && !response
            .headers()
            .contains_key(http::header::CONTENT_LENGTH)
        && let Some(length) = response.body().size_hint().exact()
    {
        response
            .headers_mut()
            .insert(http::header::CONTENT_LENGTH, length.into());
    }
    response
        .headers_mut()
        .remove(http::header::TRANSFER_ENCODING);
    *response.body_mut() = Body::new(Bytes::new());
    response
}
