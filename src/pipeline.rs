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
impl<R: IntoResponse, E: std::fmt::Display> IntoPipelineResponse for Result<Option<R>, E> {
    fn into_pipeline_response(self) -> Result<Option<Response>, RequestError> {
        self.map(|r| r.map(IntoResponse::into_response))
            .map_err(|error| RequestError::new(ErrorStage::Handler, error.to_string()))
    }
}
pub trait IntoPipelineCompletion {
    fn into_pipeline_completion(self) -> Result<(), RequestError>;
}
impl IntoPipelineCompletion for () {
    fn into_pipeline_completion(self) -> Result<(), RequestError> {
        Ok(())
    }
}
impl<E: std::fmt::Display> IntoPipelineCompletion for Result<(), E> {
    fn into_pipeline_completion(self) -> Result<(), RequestError> {
        self.map_err(|error| RequestError::new(ErrorStage::Handler, error.to_string()))
    }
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
type Before = Arc<dyn Fn(&Context<'_>) -> Result<Option<Response>, RequestError> + Send + Sync>;
type After = Arc<dyn Fn(&Context<'_>, &mut Response) -> Result<(), RequestError> + Send + Sync>;
type OnError = Arc<
    dyn Fn(&Context<'_>, &RequestError) -> Result<Option<Response>, RequestError> + Send + Sync,
>;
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
        .map_err(|mut error| {
            error.stage = stage;
            error
        })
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
        insert(
            &mut self.before,
            index,
            name,
            Arc::new(move |ctx| hook(ctx).into_pipeline_response()),
        )?;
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
        insert(
            &mut self.after,
            index,
            name,
            Arc::new(move |ctx, response| hook(ctx, response).into_pipeline_completion()),
        )?;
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
        insert(
            &mut self.errors,
            index,
            name,
            Arc::new(move |ctx, error| hook(ctx, error).into_pipeline_response()),
        )?;
        Ok(self)
    }
    pub fn replace_before<F, R>(mut self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>) -> R + Send + Sync + 'static,
        R: IntoPipelineResponse,
    {
        replace(
            &mut self.before,
            name,
            Arc::new(move |ctx| hook(ctx).into_pipeline_response()),
        )?;
        Ok(self)
    }
    pub fn replace_after<F, R>(mut self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>, &mut Response) -> R + Send + Sync + 'static,
        R: IntoPipelineCompletion,
    {
        replace(
            &mut self.after,
            name,
            Arc::new(move |ctx, response| hook(ctx, response).into_pipeline_completion()),
        )?;
        Ok(self)
    }
    pub fn replace_on_error<F, R>(mut self, name: &str, hook: F) -> Result<Self, PipelineError>
    where
        F: Fn(&Context<'_>, &RequestError) -> R + Send + Sync + 'static,
        R: IntoPipelineResponse,
    {
        replace(
            &mut self.errors,
            name,
            Arc::new(move |ctx, error| hook(ctx, error).into_pipeline_response()),
        )?;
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
    pub(crate) fn run_before(&self, ctx: &Context<'_>) -> Result<Option<Response>, RequestError> {
        for (_, hook) in &self.before {
            if let Some(response) = protected(ErrorStage::Before, || hook(ctx))? {
                return Ok(Some(response));
            }
            if let Some(response) = ctx.take_response() {
                return Ok(Some(response));
            }
        }
        Ok(None)
    }
    pub(crate) fn run_after(
        &self,
        ctx: &Context<'_>,
        response: &mut Response,
    ) -> Result<(), RequestError> {
        ctx.mark_response(response);
        for (_, hook) in &self.after {
            protected(ErrorStage::After, || hook(ctx, response))?;
            if let Some(replacement) = ctx.take_response() {
                *response = replacement;
            }
            ctx.mark_response(response);
        }
        Ok(())
    }
    pub(crate) fn run_error(
        &self,
        ctx: &Context<'_>,
        error: &RequestError,
    ) -> Result<Option<Response>, RequestError> {
        ctx.take_response();
        ctx.mark_response(&error.status.into_response());
        for (_, hook) in &self.errors {
            if let Some(response) = protected(ErrorStage::OnError, || hook(ctx, error))? {
                return Ok(Some(response));
            }
            if let Some(response) = ctx.take_response() {
                return Ok(Some(response));
            }
        }
        Ok(None)
    }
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
    fn pipeline_error(&self, ctx: &Context<'_>, error: RequestError) -> Response {
        ctx.insert(error.clone());
        match self.global_pipeline.run_error(ctx, &error) {
            Ok(Some(response)) => response,
            Ok(None) => crate::errors::generated(error.status.into_response()),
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
        let response = self.dispatch_execution(request, &mut execution).await;
        self.render_status(&execution.context, response)
    }
    async fn dispatch_execution(
        &self,
        request: &http::Request<hyper::body::Bytes>,
        execution: &mut Execution,
    ) -> Response {
        if let Some(error) = request.extensions().get::<RequestError>() {
            return self.pipeline_error(&execution.context, error.clone());
        }
        let result = match self.global_pipeline.run_before(&execution.context) {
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
            Err(error) => return self.pipeline_error(&execution.context, error),
        };
        if let Some(error) = response.extensions_mut().remove::<RequestError>() {
            return self.pipeline_error(&execution.context, error);
        }
        if let Err(error) = self
            .global_pipeline
            .run_after(&execution.context, &mut response)
        {
            return self.pipeline_error(&execution.context, error);
        }
        response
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
