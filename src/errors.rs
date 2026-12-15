use crate::pipeline::protected;
use crate::{
    Context, ErrorStage, IntoResponse, Nancy, RequestError, Response, StatusCode,
    TraceConfiguration,
};
use hyper::body::Body as _;
use std::{collections::HashMap, sync::Arc};

#[derive(Clone)]
pub(crate) struct Generated;
type Handler = Arc<dyn Fn(&Context<'_>, &Response) -> Response + Send + Sync>;
#[derive(Clone, Default)]
pub(crate) struct StatusHandlers(HashMap<StatusCode, (bool, Handler)>);
pub(crate) fn generated(mut response: Response) -> Response {
    response.extensions_mut().insert(Generated);
    response
}
impl Nancy {
    /// Replace the renderer for generated or empty responses of this status.
    /// Explicit response bodies are preserved. A second registration replaces it.
    #[doc = include_str!("../docs/errors.md")]
    pub fn status_handler<F, R>(self, status: StatusCode, handler: F) -> Self
    where
        F: Fn(&Context<'_>, &Response) -> R + Send + Sync + 'static,
        R: IntoResponse,
    {
        self.register_status_handler(status, false, handler)
    }
    /// Opt in to replacing intentional response bodies as well.
    pub fn status_handler_with_body<F, R>(self, status: StatusCode, handler: F) -> Self
    where
        F: Fn(&Context<'_>, &Response) -> R + Send + Sync + 'static,
        R: IntoResponse,
    {
        self.register_status_handler(status, true, handler)
    }
    fn register_status_handler<F, R>(
        mut self,
        status: StatusCode,
        replace_body: bool,
        handler: F,
    ) -> Self
    where
        F: Fn(&Context<'_>, &Response) -> R + Send + Sync + 'static,
        R: IntoResponse,
    {
        self.status_handlers.0.insert(
            status,
            (
                replace_body,
                Arc::new(move |ctx, r| handler(ctx, r).into_response()),
            ),
        );
        crate::routing::cache_mut(&mut self.routes);
        self
    }
    pub(crate) fn render_status(&self, ctx: &Context<'_>, response: Response) -> Response {
        let status = response.status();
        let generated = response.extensions().get::<Generated>().is_some();
        let empty = response.body().size_hint().exact() == Some(0);
        if let Some((all, handler)) = self.status_handlers.0.get(&status)
            && (*all || generated || empty)
        {
            return match protected(ErrorStage::Rendering, || {
                let mut replacement = handler(ctx, &response);
                if let Some(error) = replacement.extensions_mut().remove::<RequestError>() {
                    return Err(error);
                }
                *replacement.status_mut() = status;
                // Keep protocol metadata such as Allow unless explicitly replaced.
                for name in response.headers().keys() {
                    if !replacement.headers().contains_key(name)
                        && name != http::header::CONTENT_LENGTH
                        && name != http::header::CONTENT_TYPE
                        && name != http::header::TRANSFER_ENCODING
                    {
                        for value in response.headers().get_all(name) {
                            replacement.headers_mut().append(name, value.clone());
                        }
                    }
                }
                Ok(replacement)
            }) {
                Ok(response) => response,
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            };
        }
        if generated
            && self
                .environment
                .get::<TraceConfiguration>()
                .is_some_and(|c| c.display_error_traces)
            && let Some(error) = ctx.extension::<RequestError>()
        {
            let mut response = format!("{error}\n").into_response();
            *response.status_mut() = status;
            return response;
        }
        response
    }
}
impl RequestError {
    /// Preserve stage and status when returning an explicitly classified failure.
    pub fn response(self) -> Response {
        crate::pipeline::error_response(self)
    }
}
