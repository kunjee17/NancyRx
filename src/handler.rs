use crate::{Context, IntoResponse, Response};

/// Internal marker used to distinguish context-taking and zero-argument handlers.
#[doc(hidden)]
pub struct WithContext;

/// Adapts supported synchronous handler signatures to the same route contract.
///
/// Use `|| value` for a simple response or `|ctx: &Context| value` when the
/// handler reads request metadata. The argument marker is inferred by Rust.
pub trait RouteHandler<Args>: Send + Sync + 'static {
    #[doc(hidden)]
    fn respond(&self, context: &Context<'_>) -> Response;
}

impl<F, R> RouteHandler<()> for F
where
    F: Fn() -> R + Send + Sync + 'static,
    R: IntoResponse,
{
    fn respond(&self, _: &Context<'_>) -> Response {
        self().into_response()
    }
}

impl<F, R> RouteHandler<WithContext> for F
where
    F: Fn(&Context<'_>) -> R + Send + Sync + 'static,
    R: IntoResponse,
{
    fn respond(&self, context: &Context<'_>) -> Response {
        self(context).into_response()
    }
}
