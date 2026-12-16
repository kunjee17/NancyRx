use crate::{Nancy, RequestBody, RequestControl, Response, StatusCode, TransportConfiguration};
use hyper::{Request, body::Bytes};
use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};
use tower::{Service, ServiceExt};
type Predicate = Arc<dyn Fn(&Request<Bytes>, &Response) -> bool + Send + Sync>;
#[derive(Clone)]
pub struct PassThrough<S> {
    nancy: Nancy,
    fallback: S,
    predicate: Predicate,
}
impl<S> PassThrough<S> {
    pub fn when(
        mut self,
        predicate: impl Fn(&Request<Bytes>, &Response) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.predicate = Arc::new(predicate);
        self
    }
    pub fn statuses(self, statuses: impl IntoIterator<Item = StatusCode>) -> Self {
        let statuses: Vec<_> = statuses.into_iter().collect();
        self.when(move |_, response| statuses.contains(&response.status()))
    }
}
impl Nancy {
    /// Try this application first; default fall-through status is 404.
    /// The request body is buffered once within its configured transport limit.
    pub fn pass_through<S>(self, fallback: S) -> PassThrough<S> {
        PassThrough {
            nancy: self,
            fallback,
            predicate: Arc::new(|_, response| response.status() == StatusCode::NOT_FOUND),
        }
    }
}
impl<S, B> Service<Request<B>> for PassThrough<S>
where
    B: RequestBody,
    S: Service<Request<Bytes>, Response = Response> + Clone + Send + 'static,
    S::Future: Send,
    S::Error: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Response, S::Error>> + Send>>;
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.fallback.poll_ready(cx)
    }
    fn call(&mut self, request: Request<B>) -> Self::Future {
        let replacement = self.fallback.clone();
        let fallback = std::mem::replace(&mut self.fallback, replacement);
        let nancy = self.nancy.clone();
        let predicate = self.predicate.clone();
        Box::pin(async move {
            let limit = nancy
                .environment
                .get::<TransportConfiguration>()
                .cloned()
                .unwrap_or_default()
                .max_body_bytes;
            let (parts, body) = request.into_parts();
            let control = parts
                .extensions
                .get::<RequestControl>()
                .cloned()
                .unwrap_or_default();
            let bytes = match control.run(body.read(limit)).await {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(error)) | Err(error) => return Ok(error.response()),
            };
            let request = Request::from_parts(parts, bytes);
            let response = match nancy.oneshot(request.clone()).await {
                Ok(response) => response,
                Err(never) => match never {},
            };
            let decision = crate::pipeline::protected(crate::ErrorStage::Middleware, || {
                Ok(predicate(&request, &response))
            });
            match decision {
                Ok(true) => {
                    #[cfg(feature = "testing")]
                    if let Some(probe) = request.extensions().get::<crate::testing::Probe>() {
                        probe.take();
                    }
                    drop(response);
                    let mut fallback = fallback;
                    fallback.call(request).await
                }
                Ok(false) => Ok(response),
                Err(error) => Ok(error.response()),
            }
        })
    }
}
