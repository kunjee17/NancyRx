use crate::{ComponentConfiguration, ConfigurationError, ErrorStage, RequestError, StatusCode};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::{Body, Bytes, Incoming};
use std::{future::Future, pin::Pin};

pub type BodyFuture = Pin<Box<dyn Future<Output = Result<Bytes, RequestError>> + Send>>;
/// A bounded, owned request body. Custom streaming bodies can use `HttpBody`.
pub trait RequestBody: Send + 'static {
    fn read(self, limit: usize) -> BodyFuture;
}
#[derive(Clone, Debug)]
pub struct TransportConfiguration {
    pub max_body_bytes: usize,
}
impl Default for TransportConfiguration {
    fn default() -> Self {
        Self {
            max_body_bytes: 8 * 1024 * 1024,
        }
    }
}
impl ComponentConfiguration for TransportConfiguration {
    fn validate(&self) -> Result<(), ConfigurationError> {
        if self.max_body_bytes == 0 {
            Err(ConfigurationError("body limit must be positive".into()))
        } else {
            Ok(())
        }
    }
}
fn failure(status: StatusCode) -> RequestError {
    let mut error = RequestError::new(
        ErrorStage::Binding,
        "request body could not be read within its limit",
    );
    error.status = status;
    error
}
impl RequestBody for Bytes {
    fn read(self, limit: usize) -> BodyFuture {
        Box::pin(std::future::ready(if self.len() > limit {
            Err(failure(StatusCode::PAYLOAD_TOO_LARGE))
        } else {
            Ok(self)
        }))
    }
}
impl RequestBody for () {
    fn read(self, limit: usize) -> BodyFuture {
        Bytes::new().read(limit)
    }
}
impl RequestBody for Vec<u8> {
    fn read(self, limit: usize) -> BodyFuture {
        Bytes::from(self).read(limit)
    }
}
impl RequestBody for String {
    fn read(self, limit: usize) -> BodyFuture {
        Bytes::from(self).read(limit)
    }
}
pub struct HttpBody<B>(pub B);
impl<B> RequestBody for HttpBody<B>
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    fn read(self, limit: usize) -> BodyFuture {
        Box::pin(async move {
            Limited::new(self.0, limit)
                .collect()
                .await
                .map(|body| body.to_bytes())
                .map_err(|error| {
                    failure(if error.downcast_ref::<LengthLimitError>().is_some() {
                        StatusCode::PAYLOAD_TOO_LARGE
                    } else {
                        StatusCode::BAD_REQUEST
                    })
                })
        })
    }
}
impl RequestBody for Incoming {
    fn read(self, limit: usize) -> BodyFuture {
        HttpBody(self).read(limit)
    }
}
impl RequestBody for Full<Bytes> {
    fn read(self, limit: usize) -> BodyFuture {
        HttpBody(self).read(limit)
    }
}
