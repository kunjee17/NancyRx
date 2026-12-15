use crate::{Context, IntoResponse, Method, Nancy, Response, ResponseFuture, WithContext};
use std::{future::Future, sync::Arc};

pub trait ValidatedHandler<T, Args>: Send + Sync + 'static {
    fn respond_validated(&self, model: T, ctx: &Context<'_>) -> Response;
}
impl<T, F, R> ValidatedHandler<T, ()> for F
where
    F: Fn(T) -> R + Send + Sync + 'static,
    R: IntoResponse,
{
    fn respond_validated(&self, model: T, _: &Context<'_>) -> Response {
        self(model).into_response()
    }
}
impl<T, F, R> ValidatedHandler<T, WithContext> for F
where
    F: Fn(T, &Context<'_>) -> R + Send + Sync + 'static,
    R: IntoResponse,
{
    fn respond_validated(&self, model: T, ctx: &Context<'_>) -> Response {
        self(model, ctx).into_response()
    }
}
pub trait AsyncValidatedHandler<T, Args>: Send + Sync + 'static {
    fn respond_validated_async(&self, model: T, ctx: Context<'static>) -> ResponseFuture;
}
impl<T, F, Fut, R> AsyncValidatedHandler<T, ()> for F
where
    F: Fn(T) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: IntoResponse,
{
    fn respond_validated_async(&self, model: T, _: Context<'static>) -> ResponseFuture {
        let future = self(model);
        Box::pin(async move { future.await.into_response() })
    }
}
impl<T, F, Fut, R> AsyncValidatedHandler<T, WithContext> for F
where
    F: Fn(T, Context<'static>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: IntoResponse,
{
    fn respond_validated_async(&self, model: T, ctx: Context<'static>) -> ResponseFuture {
        let future = self(model, ctx);
        Box::pin(async move { future.await.into_response() })
    }
}
impl Nancy {
    pub fn route_validated<T, F, Args>(self, method: Method, path: &str, handler: F) -> Self
    where
        T: serde::de::DeserializeOwned + 'static,
        F: ValidatedHandler<T, Args>,
    {
        self.route(method, path, move |ctx: &Context<'_>| {
            match ctx.bind_validate::<T>() {
                Ok(model) => handler.respond_validated(model, ctx),
                Err(error) => error.into_response(),
            }
        })
    }
    pub fn post_validated<T, F, Args>(self, path: &str, handler: F) -> Self
    where
        T: serde::de::DeserializeOwned + 'static,
        F: ValidatedHandler<T, Args>,
    {
        self.route_validated(Method::POST, path, handler)
    }
    pub fn route_validated_async<T, F, Args>(self, method: Method, path: &str, handler: F) -> Self
    where
        T: serde::de::DeserializeOwned + Send + 'static,
        F: AsyncValidatedHandler<T, Args>,
    {
        let handler = Arc::new(handler);
        self.route_async(method, path, move |ctx: Context<'static>| {
            let handler = handler.clone();
            async move {
                match ctx.bind_validate::<T>() {
                    Ok(model) => handler.respond_validated_async(model, ctx).await,
                    Err(error) => error.into_response(),
                }
            }
        })
    }
    pub fn post_validated_async<T, F, Args>(self, path: &str, handler: F) -> Self
    where
        T: serde::de::DeserializeOwned + Send + 'static,
        F: AsyncValidatedHandler<T, Args>,
    {
        self.route_validated_async(Method::POST, path, handler)
    }
}
