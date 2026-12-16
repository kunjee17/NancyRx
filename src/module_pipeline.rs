use crate::pipeline::{error_response, guarded, protected};
use crate::{Context, ErrorStage, Nancy, Pipeline, RequestError, Response, Route};
use hyper::{Request, body::Bytes};
use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context as TaskContext, Poll},
};
use tower::{Layer, Service, ServiceExt};

pub type ModuleFuture = Pin<Box<dyn Future<Output = Result<Response, RequestError>> + Send>>;
pub(crate) type Middleware = Arc<dyn Fn(Route, Context<'static>) -> ModuleFuture + Send + Sync>;
#[derive(Clone)]
struct Invocation {
    route: Route,
    context: Context<'static>,
}
/// Endpoint supplied to a module's Tower layer. Calls require the invocation
/// installed by Nancy after route selection.
#[derive(Clone, Default)]
pub struct ModuleEndpoint;
impl Service<Request<Bytes>> for ModuleEndpoint {
    type Response = Response;
    type Error = RequestError;
    type Future = ModuleFuture;
    fn poll_ready(&mut self, _: &mut TaskContext<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
    fn call(&mut self, mut request: Request<Bytes>) -> Self::Future {
        Box::pin(async move {
            let Invocation { route, mut context } = request
                .extensions_mut()
                .remove::<Invocation>()
                .ok_or_else(|| {
                    RequestError::new(ErrorStage::Middleware, "missing module invocation")
                })?;
            context.refresh(&request).map_err(|_| {
                let mut error =
                    RequestError::new(ErrorStage::Middleware, "invalid middleware query");
                error.status = crate::StatusCode::BAD_REQUEST;
                error
            })?;
            route.invoke(context).await
        })
    }
}
impl Route {
    pub(crate) async fn respond(&self, context: Context<'static>) -> Response {
        let result = self.invoke(context.clone()).await;
        match result {
            Ok(response) => response,
            Err(error) => {
                crate::tracing::error(&context, error.stage);
                match self.pipeline.run_error(&context, &error).await {
                    Ok(Some(response)) => response,
                    Ok(None) => error_response(error),
                    Err(error) => error_response(error),
                }
            }
        }
    }
    fn invoke(&self, context: Context<'static>) -> ModuleFuture {
        let route = self.clone();
        Box::pin(async move {
            if let Some(middleware) = &route.middleware {
                guarded(ErrorStage::Middleware, async {
                    middleware(route.clone(), context).await
                })
                .await?
            } else {
                route.run_module(context).await
            }
        })
    }
    async fn run_module(&self, context: Context<'static>) -> Result<Response, RequestError> {
        crate::tracing::event(&context, crate::TracePhase::ModuleBefore);
        if !self.security.authentication.is_empty() {
            context.insert(crate::security::ModuleChallenge);
        }
        protected(ErrorStage::Dependency, || {
            for factory in self.state.iter() {
                factory(&context);
            }
            Ok(())
        })?;
        let security = self.security.before(&context).await?;
        let early = if security.is_some() {
            security
        } else {
            protected(ErrorStage::Before, || {
                for hook in self.before.iter() {
                    if let Some(response) = hook(&context).or_else(|| context.take_response()) {
                        return Ok(Some(response));
                    }
                }
                Ok(None)
            })?
        };
        let early = match early {
            Some(response) => Some(response),
            None => self.pipeline.run_before(&context).await?,
        };
        let mut response = match early {
            Some(response) => response,
            None => {
                crate::tracing::event(&context, crate::TracePhase::HandlerStarted);
                let response = guarded(ErrorStage::Handler, async {
                    (self.handler)(context.clone()).await
                })
                .await?;
                crate::tracing::event(&context, crate::TracePhase::HandlerFinished);
                response
            }
        };
        response = context.take_response().unwrap_or(response);
        response = crate::negotiation::resolve(&context, response);
        if let Some(error) = response.extensions().get::<crate::ValidationFailure>() {
            context.insert(error.clone());
        }
        if let Some(error) = response.extensions().get::<crate::BindingError>() {
            context.insert(error.clone());
        }
        if let Some(error) = response.extensions_mut().remove::<RequestError>() {
            return Err(error);
        }
        let mut response = self.pipeline.run_after(&context, response).await?;
        self.security.after(&context, &mut response);
        Ok(response)
    }
}
impl Nancy {
    /// Apply named hooks to this module's own routes, before or after declaration.
    pub fn module_pipeline(mut self, pipeline: Pipeline) -> Self {
        self.module_pipeline = pipeline;
        let routes = crate::routing::cache_mut(&mut self.routes);
        for index in self.own_paths.iter() {
            routes.entries[*index].1.pipeline = self.module_pipeline.clone();
        }
        self
    }
    /// Wrap this module's own routes in a real Tower service. Layers nest in
    /// registration order (the most recently registered is outermost).
    pub fn module_layer<L>(mut self, layer: L) -> Self
    where
        L: Layer<ModuleEndpoint>,
        L::Service: Service<Request<Bytes>, Response = Response> + Clone + Send + Sync + 'static,
        <L::Service as Service<Request<Bytes>>>::Future: Send + 'static,
        <L::Service as Service<Request<Bytes>>>::Error: std::fmt::Display + Send,
    {
        let service = layer.layer(ModuleEndpoint);
        // Compose layers through an endpoint carrying the previously registered
        // middleware, rather than losing its request/readiness behavior.
        let previous = self.module_middleware.clone();
        self.module_middleware = Some(Arc::new(move |mut route, context| {
            route.middleware = previous.clone();
            let mut request = context.request();
            request
                .extensions_mut()
                .insert(Invocation { route, context });
            let service = service.clone();
            Box::pin(async move {
                service
                    .oneshot(request)
                    .await
                    .map_err(|error| RequestError::new(ErrorStage::Middleware, error.to_string()))
            })
        }));
        let routes = crate::routing::cache_mut(&mut self.routes);
        for index in self.own_paths.iter() {
            routes.entries[*index].1.middleware = self.module_middleware.clone();
        }
        self
    }
}
