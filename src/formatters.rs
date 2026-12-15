use crate::{Context, ErrorStage, IntoResponse, RequestError, Response};
use serde::Serialize;

#[derive(Clone, Copy, Debug)]
pub enum TextEncoding {
    Utf8,
    Utf16Le,
    Latin1,
}
pub fn text(value: impl Into<String>) -> Response {
    value.into().into_response()
}
pub fn html(value: impl Into<String>) -> Response {
    content(value.into().into_bytes(), "text/html; charset=utf-8")
}
pub fn encoded_text(value: &str, encoding: TextEncoding) -> Result<Response, RequestError> {
    let (bytes, charset) = match encoding {
        TextEncoding::Utf8 => (value.as_bytes().to_vec(), "utf-8"),
        TextEncoding::Utf16Le => (
            value.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            "utf-16le",
        ),
        TextEncoding::Latin1 => (
            value
                .chars()
                .map(|c| u8::try_from(c as u32))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| failure("unrepresentable_text"))?,
            "iso-8859-1",
        ),
    };
    Ok(content(bytes, &format!("text/plain; charset={charset}")))
}
pub(crate) fn content(bytes: impl Into<hyper::body::Bytes>, media: &str) -> Response {
    let mut response = bytes.into().into_response();
    match media.parse() {
        Ok(value) => {
            response
                .headers_mut()
                .insert(http::header::CONTENT_TYPE, value);
            response
        }
        Err(_) => failure("invalid_response_media").response(),
    }
}
pub(crate) fn failure(message: &str) -> RequestError {
    RequestError::new(ErrorStage::Rendering, message)
}
pub struct Json<T>(pub T);
pub struct Xml<T>(pub T);
impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        match serde_json::to_vec(&self.0) {
            Ok(bytes) => {
                let mut response = content(bytes, "application/json; charset=utf-8");
                response.extensions_mut().insert(crate::cache::JsonEligible);
                response
            }
            Err(_) => failure("serialization_failed").response(),
        }
    }
}
impl<T: Serialize> IntoResponse for Xml<T> {
    fn into_response(self) -> Response {
        match quick_xml::se::to_string_with_root("model", &self.0) {
            Ok(xml) => content(xml, "application/xml; charset=utf-8"),
            Err(_) => failure("serialization_failed").response(),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Redirect {
    Temporary,
    Permanent,
    SeeOther,
    PreserveMethod,
    PreserveMethodPermanent,
}
pub fn redirect(location: &str, kind: Redirect) -> Result<Response, http::Error> {
    let code = match kind {
        Redirect::Temporary => 302,
        Redirect::Permanent => 301,
        Redirect::SeeOther => 303,
        Redirect::PreserveMethod => 307,
        Redirect::PreserveMethodPermanent => 308,
    };
    crate::response("")
        .status(code)
        .header("location", location)
        .build()
}
pub fn attachment(value: impl IntoResponse, filename: &str) -> Result<Response, http::Error> {
    let fallback: String = filename
        .chars()
        .map(|c| {
            if c.is_ascii() && !c.is_control() && c != '/' && c != '\\' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let escaped = fallback.replace('\\', "\\\\").replace('"', "\\\"");
    crate::response(value)
        .header(
            "content-disposition",
            &format!(
                "attachment; filename=\"{escaped}\"; filename*=UTF-8''{}",
                crate::encode_component(filename)
            ),
        )
        .build()
}
impl Context<'_> {
    pub fn json<T: Serialize + 'static>(&self, value: &T) -> Result<Response, RequestError> {
        crate::Serializers::current(self).render(self, value, "application/json")
    }
    pub fn xml<T: Serialize + 'static>(&self, value: &T) -> Result<Response, RequestError> {
        crate::Serializers::current(self).render(self, value, "application/xml")
    }
}
