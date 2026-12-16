use crate::{Context, IntoResponse, Nancy, Response, StatusCode};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorStage {
    Before,
    Handler,
    After,
    OnError,
    Routing,
    Condition,
    Binding,
    Dependency,
    Middleware,
    Rendering,
    Validation,
    Timeout,
    Cancelled,
}
#[derive(Clone, Debug)]
pub struct RequestError {
    pub stage: ErrorStage,
    pub message: String,
    pub status: StatusCode,
}
impl RequestError {
    pub fn new(stage: ErrorStage, message: impl Into<String>) -> Self {
        Self {
            stage,
            message: message.into(),
            status: StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}
impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.stage, self.message)
    }
}
impl std::error::Error for RequestError {}
pub(crate) fn error_response(error: RequestError) -> Response {
    let mut response = error.status.into_response();
    response.extensions_mut().insert(error);
    crate::errors::generated(response)
}
pub trait IntoPipelineResponse {
    fn into_pipeline_response(self) -> Result<Option<Response>, RequestError>;
}
impl<R: IntoResponse> IntoPipelineResponse for Option<R> {
    fn into_pipeline_response(self) -> Result<Option<Response>, RequestError> {
        Ok(self.map(IntoResponse::into_response))
    }
}
impl<R: IntoResponse, E: std::fmt::Display + 'static> IntoPipelineResponse
    for Result<Option<R>, E>
{
    fn into_pipeline_response(self) -> Result<Option<Response>, RequestError> {
        match self {
            Ok(response) => Ok(response.map(IntoResponse::into_response)),
            Err(error) => {
                if let Some(error) = (&error as &dyn std::any::Any).downcast_ref::<RequestError>() {
                    return Err(error.clone());
                }
                match crate::response::framework_failure(&error) {
                    Some(response) => Ok(Some(response)),
                    None => Err(RequestError::new(ErrorStage::Handler, error.to_string())),
                }
            }
        }
    }
}
pub trait IntoPipelineCompletion {
    fn into_pipeline_completion(self) -> Result<(), RequestError>;
    fn complete(self, _ctx: &Context<'_>) -> Result<(), RequestError>
    where
        Self: Sized,
    {
        self.into_pipeline_completion()
    }
}
impl IntoPipelineCompletion for () {
    fn into_pipeline_completion(self) -> Result<(), RequestError> {
        Ok(())
    }
}
impl<E: std::fmt::Display + 'static> IntoPipelineCompletion for Result<(), E> {
    fn into_pipeline_completion(self) -> Result<(), RequestError> {
        self.map_err(|error| completion_error(error, None))
    }
    fn complete(self, ctx: &Context<'_>) -> Result<(), RequestError> {
        self.map_err(|error| completion_error(error, Some(ctx)))
    }
}
fn completion_error<E: std::fmt::Display + 'static>(
    error: E,
    ctx: Option<&Context<'_>>,
) -> RequestError {
    if let Some(response) = crate::response::framework_failure(&error) {
        if let Some(ctx) = ctx {
            remember_failure(ctx, &response);
        }
        if let Some(error) = response.extensions().get::<RequestError>() {
            return error.clone();
        }
    }
    RequestError::new(ErrorStage::Handler, error.to_string())
}
pub(crate) fn remember_failure(ctx: &Context<'_>, response: &Response) {
    if let Some(error) = response.extensions().get::<crate::BindingError>() {
        ctx.insert(error.clone());
    }
    if let Some(error) = response.extensions().get::<crate::ValidationFailure>() {
        ctx.insert(error.clone());
    }
}
fn classified(stage: ErrorStage, mut error: RequestError) -> RequestError {
    if stage == ErrorStage::OnError {
        error.stage = stage;
        error.status = StatusCode::INTERNAL_SERVER_ERROR;
    } else if !matches!(error.stage, ErrorStage::Binding | ErrorStage::Validation) {
        error.stage = stage;
    }
    error
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineError(pub String);
impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PipelineError {}
#[derive(Clone, Copy)]
pub enum PipelineStage {
    Before,
    After,
    OnError,
}
type HookFuture<T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, RequestError>> + Send>>;
type Before = Arc<dyn Fn(Context<'static>) -> HookFuture<Option<Response>> + Send + Sync>;
type After = Arc<dyn Fn(Context<'static>, Response) -> HookFuture<Response> + Send + Sync>;
type OnError =
    Arc<dyn Fn(Context<'static>, RequestError) -> HookFuture<Option<Response>> + Send + Sync>;
fn sync_before<F, R>(hook: F) -> Before
where
    F: Fn(&Context<'_>) -> R + Send + Sync + 'static,
    R: IntoPipelineResponse,
{
    Arc::new(move |ctx| Box::pin(std::future::ready(hook(&ctx).into_pipeline_response())))
}
fn sync_after<F, R>(hook: F) -> After
where
    F: Fn(&Context<'_>, &mut Response) -> R + Send + Sync + 'static,
    R: IntoPipelineCompletion,
{
    Arc::new(move |ctx, mut response| {
        let result = hook(&ctx, &mut response).complete(&ctx).map(|()| response);
        Box::pin(std::future::ready(result))
    })
}
fn sync_error<F, R>(hook: F) -> OnError
where
    F: Fn(&Context<'_>, &RequestError) -> R + Send + Sync + 'static,
    R: IntoPipelineResponse,
{
    Arc::new(move |ctx, error| {
        Box::pin(std::future::ready(
            hook(&ctx, &error).into_pipeline_response(),
        ))
    })
}
#[doc = include_str!("../docs/pipelines.md")]
#[derive(Clone, Default)]
pub struct Pipeline {
    before: Vec<(String, Before)>,
    after: Vec<(String, After)>,
    errors: Vec<(String, OnError)>,
}
fn insert<T>(
    hooks: &mut Vec<(String, T)>,
    index: usize,
    name: &str,
    hook: T,
) -> Result<(), PipelineError> {
    if name.trim().is_empty() || index > hooks.len() || hooks.iter().any(|(n, _)| n == name) {
        return Err(PipelineError(format!(
            "invalid insertion or duplicate hook: {name}"
        )));
    }
    hooks.insert(index, (name.into(), hook));
    Ok(())
}
fn replace<T>(hooks: &mut [(String, T)], name: &str, hook: T) -> Result<(), PipelineError> {
    let entry = hooks
        .iter_mut()
        .find(|(n, _)| n == name)
        .ok_or_else(|| PipelineError(format!("missing hook: {name}")))?;
    entry.1 = hook;
    Ok(())
}
fn remove<T>(hooks: &mut Vec<(String, T)>, name: &str) -> Result<(), PipelineError> {
    let index = hooks
        .iter()
        .position(|(n, _)| n == name)
        .ok_or_else(|| PipelineError(format!("missing hook: {name}")))?;
    hooks.remove(index);
    Ok(())
}
pub(crate) fn protected<T>(
    stage: ErrorStage,
    f: impl FnOnce() -> Result<T, RequestError>,
) -> Result<T, RequestError> {
    catch_unwind(AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err(RequestError::new(stage, "callback panicked")))
        .map_err(|error| classified(stage, error))
}
impl Pipeline {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn before<F, R>(self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>) -> R + Send + Sync + 'static,
        R: IntoPipelineResponse,
    {
        let index = self.before.len();
        self.before_at(index, name, hook)
    }
    pub fn before_at<F, R>(
        mut self,
        index: usize,
        name: &str,
        hook: F,
    ) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>) -> R + Send + Sync + 'static,
        R: IntoPipelineResponse,
    {
        insert(&mut self.before, index, name, sync_before(hook))?;
        Ok(self)
    }
    pub fn after<F, R>(self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>, &mut Response) -> R + Send + Sync + 'static,
        R: IntoPipelineCompletion,
    {
        let index = self.after.len();
        self.after_at(index, name, hook)
    }
    pub fn after_at<F, R>(
        mut self,
        index: usize,
        name: &str,
        hook: F,
    ) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>, &mut Response) -> R + Send + Sync + 'static,
        R: IntoPipelineCompletion,
    {
        insert(&mut self.after, index, name, sync_after(hook))?;
        Ok(self)
    }
    pub fn on_error<F, R>(self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>, &RequestError) -> R + Send + Sync + 'static,
        R: IntoPipelineResponse,
    {
        let index = self.errors.len();
        self.on_error_at(index, name, hook)
    }
    pub fn on_error_at<F, R>(
        mut self,
        index: usize,
        name: &str,
        hook: F,
    ) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>, &RequestError) -> R + Send + Sync + 'static,
        R: IntoPipelineResponse,
    {
        insert(&mut self.errors, index, name, sync_error(hook))?;
        Ok(self)
    }
    pub fn replace_before<F, R>(mut self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>) -> R + Send + Sync + 'static,
        R: IntoPipelineResponse,
    {
        replace(&mut self.before, name, sync_before(hook))?;
        Ok(self)
    }
    pub fn replace_after<F, R>(mut self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>, &mut Response) -> R + Send + Sync + 'static,
        R: IntoPipelineCompletion,
    {
        replace(&mut self.after, name, sync_after(hook))?;
        Ok(self)
    }
    pub fn replace_on_error<F, R>(mut self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>, &RequestError) -> R + Send + Sync + 'static,
        R: IntoPipelineResponse,
    {
        replace(&mut self.errors, name, sync_error(hook))?;
        Ok(self)
    }
    pub fn remove(mut self, stage: PipelineStage, name: &str) -> Result<Self, PipelineError> {
        match stage {
            PipelineStage::Before => remove(&mut self.before, name),
            PipelineStage::After => remove(&mut self.after, name),
            PipelineStage::OnError => remove(&mut self.errors, name),
        }?;
        Ok(self)
    }
    pub(crate) async fn run_before(
        &self,
        ctx: &Context<'static>,
    ) -> Result<Option<Response>, RequestError> {
        for (_, hook) in &self.before {
            if let Some(response) =
                guarded_result(ErrorStage::Before, async { hook(ctx.clone()).await }).await?
            {
                return Ok(Some(response));
            }
            if let Some(response) = ctx.take_response() {
                return Ok(Some(response));
            }
        }
        Ok(None)
    }
    pub(crate) async fn run_after(
        &self,
        ctx: &Context<'static>,
        mut response: Response,
    ) -> Result<Response, RequestError> {
        crate::tracing::event(ctx, crate::TracePhase::After);
        ctx.mark_response(&response);
        for (_, hook) in &self.after {
            response = guarded_result(ErrorStage::After, async {
                hook(ctx.clone(), response).await
            })
            .await?;
            if let Some(replacement) = ctx.take_response() {
                response = replacement;
            }
            remember_failure(ctx, &response);
            if let Some(error) = response.extensions_mut().remove::<RequestError>() {
                return Err(classified(ErrorStage::After, error));
            }
            ctx.mark_response(&response);
        }
        Ok(response)
    }
    pub(crate) async fn run_error(
        &self,
        ctx: &Context<'static>,
        error: &RequestError,
    ) -> Result<Option<Response>, RequestError> {
        ctx.take_response();
        ctx.mark_response(&error.status.into_response());
        for (_, hook) in &self.errors {
            if let Some(response) = guarded_result(ErrorStage::OnError, async {
                hook(ctx.clone(), error.clone()).await
            })
            .await?
            {
                remember_failure(ctx, &response);
                if let Some(error) = response.extensions().get::<RequestError>() {
                    return Err(classified(ErrorStage::OnError, error.clone()));
                }
                return Ok(Some(response));
            }
            if let Some(response) = ctx.take_response() {
                remember_failure(ctx, &response);
                if let Some(error) = response.extensions().get::<RequestError>() {
                    return Err(classified(ErrorStage::OnError, error.clone()));
                }
                return Ok(Some(response));
            }
        }
        Ok(None)
    }
}
async fn guarded_result<T, F>(stage: ErrorStage, future: F) -> Result<T, RequestError>
where
    F: std::future::Future<Output = Result<T, RequestError>>,
{
    guarded(stage, future)
        .await?
        .map_err(|error| classified(stage, error))
}
pub(crate) struct Execution {
    pub context: Context<'static>,
}
impl Nancy {
    pub fn global_pipeline(mut self, pipeline: Pipeline) -> Self {
        self.global_pipeline = pipeline;
        crate::routing::cache_mut(&mut self.routes);
        self
    }
    async fn pipeline_error(&self, ctx: &Context<'static>, error: RequestError) -> Response {
        crate::tracing::error(ctx, error.stage);
        ctx.insert(error.clone());
        match self.global_pipeline.run_error(ctx, &error).await {
            Ok(Some(response)) => response,
            Ok(None) => {
                if error.stage == ErrorStage::Validation
                    && let Some(validation) = ctx.extension::<crate::ValidationFailure>()
                {
                    return crate::errors::generated(validation.public_response());
                }
                if error.stage == ErrorStage::Binding
                    && let Some(binding) = ctx.extension::<crate::BindingError>()
                {
                    binding.public_response()
                } else {
                    crate::errors::generated(error.status.into_response())
                }
            }
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }
    pub(crate) async fn dispatch_pipeline(
        &self,
        request: &http::Request<hyper::body::Bytes>,
    ) -> Response {
        let route = crate::metadata::unresolved(request.method().clone());
        let Ok(context) = Context::for_request(
            request,
            crate::Parameters::default(),
            &route,
            &crate::Parameters::default(),
            &self.configuration.application_base,
            &self.environment,
        ) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let mut execution = Execution { context };
        if let Err(error) = crate::proxy::prepare(&execution.context) {
            return self.pipeline_error(&execution.context, error).await;
        }
        if let Some(response) = crate::security::transport_guard(&execution.context) {
            return response;
        }
        if let Err(error) = protected(ErrorStage::Before, || {
            crate::sessions::prepare(&execution.context).map_err(|_| {
                crate::security::request_error("session_unavailable", StatusCode::BAD_REQUEST)
            })
        }) {
            return self.pipeline_error(&execution.context, error).await;
        }
        let mut request = request.clone();
        if request.extensions().get::<RequestError>().is_none() {
            match crate::culture::prepare(&mut execution.context).await {
                Ok(Some(uri)) => {
                    let original = request.uri().clone();
                    request
                        .extensions_mut()
                        .insert(crate::OriginalRequestUri(original));
                    *request.uri_mut() = uri;
                    if execution.context.refresh(&request).is_err() {
                        return StatusCode::BAD_REQUEST.into_response();
                    }
                }
                Ok(None) => {}
                Err(error) => return self.pipeline_error(&execution.context, error).await,
            }
        }
        if request.extensions().get::<RequestError>().is_none()
            && let Some(content) = self.environment.get::<crate::StaticContent>()
        {
            match content.respond(&execution.context).await {
                Ok(Some(response)) => return crate::security::finish(&execution.context, response),
                Ok(None) => {}
                Err(error) => return self.pipeline_error(&execution.context, error).await,
            }
        }
        let response = match crate::security::before_global(&execution.context).await {
            Ok(Some(response)) => response,
            Ok(None) => self.dispatch_execution(&request, &mut execution).await,
            Err(error) => self.pipeline_error(&execution.context, error).await,
        };
        let response = match crate::cache::jsonp(&execution.context, response).await {
            Ok(response) => response,
            Err(error) => self.pipeline_error(&execution.context, error).await,
        };
        let response = self.render_status(&execution.context, response);
        crate::security::finish(&execution.context, response)
    }
    async fn dispatch_execution(
        &self,
        request: &http::Request<hyper::body::Bytes>,
        execution: &mut Execution,
    ) -> Response {
        crate::tracing::event(&execution.context, crate::TracePhase::Before);
        if let Some(error) = request.extensions().get::<RequestError>() {
            return self.pipeline_error(&execution.context, error.clone()).await;
        }
        let custom_body = execution
            .context
            .header("content-type")
            .is_some_and(|value| {
                crate::Bindings::current(&execution.context).handles_body(
                    &value
                        .split(';')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_ascii_lowercase(),
                )
            });
        if !custom_body
            && crate::multipart::supports(&execution.context)
            && let Err(error) = execution.context.multipart().await
        {
            let mut failure = RequestError::new(ErrorStage::Binding, "multipart binding failed");
            failure.status = error.status;
            return self.pipeline_error(&execution.context, failure).await;
        }
        let favicon = match self.environment.get::<crate::StaticContent>() {
            Some(content) => content.favicon_response(&execution.context),
            None => Ok(None),
        };
        let before = match favicon {
            Ok(None) => self.global_pipeline.run_before(&execution.context).await,
            other => other,
        };
        let result = match before {
            Ok(Some(response)) => Ok(response),
            Ok(None) => {
                guarded(ErrorStage::Handler, async {
                    self.dispatch_core(request, execution).await
                })
                .await
            }
            Err(error) => Err(error),
        };
        let mut response = match result {
            Ok(response) => response,
            Err(error) => return self.pipeline_error(&execution.context, error).await,
        };
        response = crate::negotiation::resolve(&execution.context, response);
        remember_failure(&execution.context, &response);
        if let Some(error) = response.extensions_mut().remove::<RequestError>() {
            return self.pipeline_error(&execution.context, error).await;
        }
        match self
            .global_pipeline
            .run_after(&execution.context, response)
            .await
        {
            Ok(response) => response,
            Err(error) => self.pipeline_error(&execution.context, error).await,
        }
    }
}

pub(crate) async fn guarded<F: std::future::Future>(
    stage: ErrorStage,
    future: F,
) -> Result<F::Output, RequestError> {
    let mut future = Box::pin(future);
    std::future::poll_fn(move |cx| {
        match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(cx))) {
            Ok(poll) => poll.map(Ok),
            Err(_) => std::task::Poll::Ready(Err(RequestError::new(stage, "callback panicked"))),
        }
    })
    .await
}

fn async_before<F, Fut, R>(hook: F) -> Before
where
    F: Fn(Context<'static>) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = R> + Send + 'static,
    R: IntoPipelineResponse,
{
    Arc::new(move |ctx| {
        let future = hook(ctx);
        Box::pin(async move {
            let value = future.await;
            value.into_pipeline_response()
        })
    })
}

fn async_after<F, Fut, R>(hook: F) -> After
where
    F: Fn(Context<'static>, Response) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = R> + Send + 'static,
    R: IntoResponse,
{
    Arc::new(move |ctx, response| {
        let future = hook(ctx, response);
        Box::pin(async move {
            let value = future.await;
            Ok(value.into_response())
        })
    })
}

fn async_on_error<F, Fut, R>(hook: F) -> OnError
where
    F: Fn(Context<'static>, RequestError) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = R> + Send + 'static,
    R: IntoPipelineResponse,
{
    Arc::new(move |ctx, error| {
        let future = hook(ctx, error);
        Box::pin(async move {
            let value = future.await;
            value.into_pipeline_response()
        })
    })
}

impl Pipeline {
    pub fn before_async<F, Fut, R>(self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(Context<'static>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: IntoPipelineResponse,
    {
        let index = self.before.len();
        self.before_async_at(index, name, hook)
    }
    pub fn before_async_at<F, Fut, R>(
        mut self,
        index: usize,
        name: &str,
        hook: F,
    ) -> Result<Self, PipelineError>
    where
        F: Fn(Context<'static>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: IntoPipelineResponse,
    {
        insert(&mut self.before, index, name, async_before(hook))?;
        Ok(self)
    }
    pub fn replace_before_async<F, Fut, R>(
        mut self,
        name: &str,
        hook: F,
    ) -> Result<Self, PipelineError>
    where
        F: Fn(Context<'static>) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: IntoPipelineResponse,
    {
        replace(&mut self.before, name, async_before(hook))?;
        Ok(self)
    }
    pub fn after_async<F, Fut, R>(self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(Context<'static>, Response) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: IntoResponse,
    {
        let index = self.after.len();
        self.after_async_at(index, name, hook)
    }
    pub fn after_async_at<F, Fut, R>(
        mut self,
        index: usize,
        name: &str,
        hook: F,
    ) -> Result<Self, PipelineError>
    where
        F: Fn(Context<'static>, Response) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: IntoResponse,
    {
        insert(&mut self.after, index, name, async_after(hook))?;
        Ok(self)
    }
    pub fn replace_after_async<F, Fut, R>(
        mut self,
        name: &str,
        hook: F,
    ) -> Result<Self, PipelineError>
    where
        F: Fn(Context<'static>, Response) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: IntoResponse,
    {
        replace(&mut self.after, name, async_after(hook))?;
        Ok(self)
    }
    pub fn on_error_async<F, Fut, R>(self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(Context<'static>, RequestError) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: IntoPipelineResponse,
    {
        let index = self.errors.len();
        self.on_error_async_at(index, name, hook)
    }
    pub fn on_error_async_at<F, Fut, R>(
        mut self,
        index: usize,
        name: &str,
        hook: F,
    ) -> Result<Self, PipelineError>
    where
        F: Fn(Context<'static>, RequestError) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: IntoPipelineResponse,
    {
        insert(&mut self.errors, index, name, async_on_error(hook))?;
        Ok(self)
    }
    pub fn replace_on_error_async<F, Fut, R>(
        mut self,
        name: &str,
        hook: F,
    ) -> Result<Self, PipelineError>
    where
        F: Fn(Context<'static>, RequestError) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: IntoPipelineResponse,
    {
        replace(&mut self.errors, name, async_on_error(hook))?;
        Ok(self)
    }
}
