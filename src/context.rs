use std::collections::HashMap;

use hyper::{HeaderMap, Method, Request, Uri};
use percent_encoding::percent_decode_str;

/// Metadata and decoded path captures for one matched request.
pub struct Context<'a> {
    /// Captures are decoded once, after routing. Encoded slashes remain data.
    pub params: HashMap<String, String>,
    headers: &'a HeaderMap,
    method: &'a Method,
    uri: &'a Uri,
}

impl<'a> Context<'a> {
    /// Read a decoded capture, or `None` if it is not part of this route.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.get(name).map(String::as_str)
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

    pub(crate) fn for_request<B>(
        request: &'a Request<B>,
        params: &matchit::Params<'_, '_>,
    ) -> Result<Self, ()> {
        let params = params
            .iter()
            .map(|(name, value)| Ok((name.to_owned(), decode_parameter(value)?)))
            .collect::<Result<_, ()>>()?;

        Ok(Self {
            params,
            headers: request.headers(),
            method: request.method(),
            uri: request.uri(),
        })
    }
}

fn decode_parameter(value: &str) -> Result<String, ()> {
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
