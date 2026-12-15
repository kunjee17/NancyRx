use crate::{Context, ErrorStage, Nancy, RequestError, Response};
use std::{future::Future, pin::Pin, time::Duration};
use tokio::time::Instant;
pub use tokio_util::sync::CancellationToken;
use tower::{Service, ServiceExt};

pub type ResponseFuture = Pin<Box<dyn Future<Output = Response> + Send>>;
#[doc = include_str!("../docs/async.md")]
pub trait AsyncRouteHandler<Args>: Send + Sync + 'static {
    fn respond_async(&self, context: Context<'static>) -> ResponseFuture;
}
impl<F, Fut, R> AsyncRouteHandler<()> for F
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: crate::IntoResponse,
{
    fn respond_async(&self, _: Context<'static>) -> ResponseFuture {
        let future = self();
        Box::pin(async move { future.await.into_response() })
    }
}
impl<F, Fut, R> AsyncRouteHandler<crate::WithContext> for F
where
    F: Fn(Context<'static>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: crate::IntoResponse,
{
    fn respond_async(&self, ctx: Context<'static>) -> ResponseFuture {
        let future = self(ctx);
        Box::pin(async move { future.await.into_response() })
    }
}
/// Cancellation/deadline shared with downstream work. Each dispatched request
/// derives its own child, so completing it never cancels its caller or siblings.
#[derive(Clone, Debug)]
pub struct RequestControl {
    pub(crate) cancellation: CancellationToken,
    pub(crate) deadline: Option<Instant>,
}
impl Default for RequestControl {
    fn default() -> Self {
        Self::new(CancellationToken::new())
    }
}
impl RequestControl {
    pub fn new(cancellation: CancellationToken) -> Self {
        Self {
            cancellation,
            deadline: None,
        }
    }
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.deadline = Some(deadline);
        self
    }
    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancellation.clone()
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }
    pub async fn cancelled(&self) {
        self.cancellation.cancelled().await;
    }
    pub(crate) fn child(&self, timeout: Option<Duration>) -> Self {
        let deadline = timeout.map(|d| Instant::now() + d);
        Self {
            cancellation: self.cancellation.child_token(),
            deadline: match (self.deadline, deadline) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        }
    }
    pub async fn run<F: Future>(&self, future: F) -> Result<F::Output, RequestError> {
        if let Some(deadline) = self.deadline {
            tokio::select! { biased;
                _=self.cancellation.cancelled()=>Err(control_error(false)),
                _=tokio::time::sleep_until(deadline)=>Err(control_error(true)),
                result=future=>Ok(result),
            }
        } else {
            tokio::select! { biased;
                _=self.cancellation.cancelled()=>Err(control_error(false)),
                result=future=>Ok(result),
            }
        }
    }
}
fn control_error(timeout: bool) -> RequestError {
    let mut error = RequestError::new(
        if timeout {
            ErrorStage::Timeout
        } else {
            ErrorStage::Cancelled
        },
        if timeout {
            "request deadline elapsed"
        } else {
            "request cancelled"
        },
    );
    error.status = if timeout {
        crate::StatusCode::GATEWAY_TIMEOUT
    } else {
        crate::StatusCode::REQUEST_TIMEOUT
    };
    error
}
impl Context<'_> {
    pub fn request_control(&self) -> RequestControl {
        self.upstream
            .get::<RequestControl>()
            .cloned()
            .unwrap_or_default()
    }
    pub async fn call_service<S, B>(
        &self,
        service: S,
        mut request: http::Request<B>,
    ) -> Result<S::Response, RequestError>
    where
        S: Service<http::Request<B>>,
        S::Error: std::fmt::Display,
    {
        let control = self.request_control();
        request.extensions_mut().insert(control.clone());
        control
            .run(async {
                service
                    .oneshot(request)
                    .await
                    .map_err(|e| RequestError::new(ErrorStage::Middleware, e.to_string()))
            })
            .await?
    }
}
impl Nancy {
    pub(crate) fn control_response(
        &self,
        request: &http::Request<hyper::body::Bytes>,
        error: RequestError,
    ) -> Response {
        use crate::IntoResponse;
        let route = crate::metadata::unresolved(request.method().clone());
        let Ok(ctx) = Context::for_request(
            request,
            crate::Parameters::default(),
            &route,
            &crate::Parameters::default(),
            &self.configuration.application_base,
            &self.environment,
        ) else {
            return error.status.into_response();
        };
        ctx.insert(error.clone());
        self.render_status(&ctx, crate::errors::generated(error.status.into_response()))
    }
    pub fn request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = Some(timeout);
        self
    }
    pub fn route_async<F, Args>(self, method: crate::Method, path: &str, handler: F) -> Self
    where
        F: AsyncRouteHandler<Args>,
    {
        self.register_handler(
            method,
            path,
            std::sync::Arc::new(move |ctx| handler.respond_async(ctx)),
            None,
        )
    }
    pub fn route_when_async<F, Args, C, R>(
        self,
        method: crate::Method,
        path: &str,
        condition: C,
        handler: F,
    ) -> Self
    where
        F: AsyncRouteHandler<Args>,
        C: Fn(&Context<'_>) -> R + Send + Sync + 'static,
        R: crate::IntoCondition,
    {
        self.register_handler(
            method,
            path,
            std::sync::Arc::new(move |ctx| handler.respond_async(ctx)),
            Some(std::sync::Arc::new(move |ctx| {
                condition(ctx).into_condition()
            })),
        )
    }
}
macro_rules! async_verb {
    ($name:ident, $method:ident) => {
        impl Nancy {
            pub fn $name<F, Args>(self, path: &str, handler: F) -> Self
            where
                F: AsyncRouteHandler<Args>,
            {
                self.route_async(crate::Method::$method, path, handler)
            }
        }
    };
}
async_verb!(get_async, GET);
async_verb!(post_async, POST);
async_verb!(put_async, PUT);
async_verb!(patch_async, PATCH);
async_verb!(delete_async, DELETE);
async_verb!(head_async, HEAD);
async_verb!(options_async, OPTIONS);
