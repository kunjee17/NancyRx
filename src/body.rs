use futures_util::{Stream, StreamExt};
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Body as HttpBody, Bytes, Frame, SizeHint};
use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

pub type BodyError = Box<dyn std::error::Error + Send + Sync>;
enum Inner {
    Buffered(Full<Bytes>),
    Stream(UnsyncBoxBody<Bytes, BodyError>),
}
/// Owned HTTP response body. Streaming bodies pull one frame at a time.
#[doc = include_str!("../docs/streaming.md")]
pub struct Body {
    inner: Inner,
    cancellation: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
    guard: Option<tokio_util::sync::DropGuard>,
    trace: Option<Box<crate::tracing::TraceGuard>>,
}
impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Body")
            .field("streaming", &self.is_streaming())
            .finish()
    }
}
impl Body {
    pub fn factory<F, S, E>(factory: F) -> Self
    where
        F: FnOnce() -> Result<S, E> + Send + 'static,
        S: Stream<Item = Result<Bytes, E>> + Send + 'static,
        E: Into<BodyError>,
    {
        use futures_util::TryStreamExt;
        Self::stream(
            futures_util::stream::once(async move {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(factory))
                    .map_err(|_| -> BodyError {
                        std::io::Error::other("body factory panicked").into()
                    })?
                    .map(|stream| stream.map_err(Into::<BodyError>::into))
                    .map_err(Into::<BodyError>::into)
            })
            .try_flatten(),
        )
    }
    pub fn new(bytes: Bytes) -> Self {
        Self {
            inner: Inner::Buffered(Full::new(bytes)),
            cancellation: None,
            guard: None,
            trace: None,
        }
    }
    pub fn from_http<B>(body: B) -> Self
    where
        B: HttpBody<Data = Bytes> + Send + 'static,
        B::Error: Into<BodyError>,
    {
        Self {
            inner: Inner::Stream(body.map_err(Into::into).boxed_unsync()),
            cancellation: None,
            guard: None,
            trace: None,
        }
    }
    pub fn stream<S, E>(stream: S) -> Self
    where
        S: Stream<Item = Result<Bytes, E>> + Send + 'static,
        E: Into<BodyError>,
    {
        Self::from_http(StreamBody::new(stream.map(|chunk| chunk.map(Frame::data))))
    }
    pub fn is_streaming(&self) -> bool {
        matches!(self.inner, Inner::Stream(_))
    }
    pub(crate) fn traced(&mut self, trace: crate::tracing::TraceGuard) {
        if trace.is_active() {
            self.trace = Some(Box::new(trace));
        }
    }
    pub(crate) fn controlled(
        &mut self,
        control: crate::RequestControl,
        guard: tokio_util::sync::DropGuard,
    ) {
        self.guard = Some(guard);
        self.cancellation = Some(Box::pin(async move {
            let _ = control.run(std::future::pending::<()>()).await;
        }));
    }
    fn release(&mut self) {
        self.inner = Inner::Buffered(Full::new(Bytes::new()));
        self.cancellation = None;
        self.guard = None;
    }
}
impl HttpBody for Body {
    type Data = Bytes;
    type Error = BodyError;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BodyError>>> {
        if self
            .cancellation
            .as_mut()
            .is_some_and(|f| f.as_mut().poll(cx).is_ready())
        {
            if let Some(mut trace) = self.trace.take() {
                trace.finish(crate::TraceOutcome::Cancelled);
            }
            self.release();
            return Poll::Ready(Some(Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "response cancelled",
            )
            .into())));
        }
        let result = match &mut self.inner {
            Inner::Buffered(body) => Pin::new(body)
                .poll_frame(cx)
                .map(|frame| frame.map(|result| result.map_err(|never| match never {}))),
            Inner::Stream(body) => Pin::new(body).poll_frame(cx),
        };
        if matches!(&result, Poll::Ready(Some(Ok(_))))
            && self.is_end_stream()
            && let Some(mut trace) = self.trace.take()
        {
            trace.finish(crate::TraceOutcome::Completed);
        }
        if matches!(&result, Poll::Ready(None | Some(Err(_)))) {
            if let Some(mut trace) = self.trace.take() {
                trace.finish(if matches!(&result, Poll::Ready(Some(Err(_)))) {
                    crate::TraceOutcome::BodyError
                } else {
                    crate::TraceOutcome::Completed
                });
            }
            self.release();
        }
        result
    }
    fn size_hint(&self) -> SizeHint {
        match &self.inner {
            Inner::Buffered(b) => b.size_hint(),
            Inner::Stream(b) => b.size_hint(),
        }
    }
    fn is_end_stream(&self) -> bool {
        match &self.inner {
            Inner::Buffered(b) => b.is_end_stream(),
            Inner::Stream(b) => b.is_end_stream(),
        }
    }
}

/// Bound materialization explicitly; streaming is the default for owned bodies.
pub async fn materialize(
    response: crate::Response,
    limit: usize,
) -> Result<crate::Response, BodyError> {
    let (mut parts, body) = response.into_parts();
    let bytes = http_body_util::Limited::new(body, limit)
        .collect()
        .await?
        .to_bytes();
    parts.headers.remove(http::header::TRANSFER_ENCODING);
    parts
        .headers
        .insert(http::header::CONTENT_LENGTH, bytes.len().into());
    Ok(crate::Response::from_parts(parts, Body::new(bytes)))
}

/// Stat before headers; defer opening/reading the file until the body is polled.
pub async fn file(
    path: impl AsRef<std::path::Path>,
    content_type: &str,
) -> Result<crate::Response, crate::RequestError> {
    use futures_util::TryStreamExt;
    let path = path.as_ref().to_owned();
    let metadata = tokio::fs::metadata(&path).await.map_err(file_error)?;
    if !metadata.is_file() {
        return Err(file_error(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "not a file",
        )));
    }
    let stream = futures_util::stream::once(async move {
        tokio::fs::File::open(path)
            .await
            .map(|file| tokio_util::io::ReaderStream::with_capacity(file, 64 * 1024))
    })
    .try_flatten();
    let mut response = crate::Response::new(Body::stream(stream));
    response.headers_mut().insert(
        http::header::CONTENT_TYPE,
        content_type
            .parse()
            .map_err(|_| crate::formatters::failure("invalid_content_type"))?,
    );
    response
        .headers_mut()
        .insert(http::header::CONTENT_LENGTH, metadata.len().into());
    Ok(response)
}
fn file_error(error: std::io::Error) -> crate::RequestError {
    let mut failure = crate::formatters::failure("file_response_failed");
    failure.status = match error.kind() {
        std::io::ErrorKind::NotFound => crate::StatusCode::NOT_FOUND,
        std::io::ErrorKind::PermissionDenied => crate::StatusCode::FORBIDDEN,
        _ => crate::StatusCode::INTERNAL_SERVER_ERROR,
    };
    failure
}
