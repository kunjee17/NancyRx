use crate::{Environment, IntoResponse, Nancy, Response, StatusCode};
use http::{HeaderMap, Method, Request, Uri};
use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context as TaskContext, Poll},
};
use tower::Service;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LifecycleError(pub String);
impl std::fmt::Display for LifecycleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for LifecycleError {}
impl From<crate::ConfigurationError> for LifecycleError {
    fn from(error: crate::ConfigurationError) -> Self {
        Self(error.0)
    }
}
#[derive(Default)]
pub struct Cleanup(Option<Box<dyn FnOnce() + Send>>);
impl Cleanup {
    pub fn new(f: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(f)))
    }
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(cleanup) = self.0.take() {
            cleanup();
        }
    }
}
pub struct RequestInfo {
    pub method: Method,
    pub uri: Uri,
    pub headers: HeaderMap,
    pub environment: Arc<Environment>,
    extensions: Mutex<http::Extensions>,
}
impl RequestInfo {
    pub fn insert<T: Clone + Send + Sync + 'static>(&self, value: T) -> Option<T> {
        self.extensions.lock().unwrap().insert(value)
    }
    pub fn extension<T: Clone + Send + Sync + 'static>(&self) -> Option<T> {
        self.extensions.lock().unwrap().get::<T>().cloned()
    }
}
type Initializer = Box<dyn FnOnce(&mut Nancy) -> Result<Cleanup, LifecycleError> + Send>;
type Startup = Box<dyn FnOnce(&Nancy) -> Result<Cleanup, LifecycleError> + Send>;
type RequestHook = Arc<dyn Fn(&RequestInfo) -> Result<(), LifecycleError> + Send + Sync>;
#[doc = include_str!("../docs/lifecycle.md")]
pub struct Bootstrapper {
    app: Nancy,
    initialize: Vec<Initializer>,
    startup: Vec<Startup>,
    request_start: Vec<RequestHook>,
    request_end: Vec<RequestHook>,
}
impl Bootstrapper {
    pub fn initialize(
        mut self,
        hook: impl FnOnce(&mut Nancy) -> Result<Cleanup, LifecycleError> + Send + 'static,
    ) -> Self {
        self.initialize.push(Box::new(hook));
        self
    }
    pub fn startup(
        mut self,
        hook: impl FnOnce(&Nancy) -> Result<Cleanup, LifecycleError> + Send + 'static,
    ) -> Self {
        self.startup.push(Box::new(hook));
        self
    }
    pub fn request_start(
        mut self,
        hook: impl Fn(&RequestInfo) -> Result<(), LifecycleError> + Send + Sync + 'static,
    ) -> Self {
        self.request_start.push(Arc::new(hook));
        self
    }
    pub fn request_end(
        mut self,
        hook: impl Fn(&RequestInfo) -> Result<(), LifecycleError> + Send + Sync + 'static,
    ) -> Self {
        self.request_end.push(Arc::new(hook));
        self
    }
    pub fn build(mut self) -> Result<Application, LifecycleError> {
        let mut runtime = Runtime {
            cleanups: Mutex::new(Vec::new()),
            request_start: self.request_start,
            request_end: self.request_end,
        };
        for hook in self.initialize {
            runtime
                .cleanups
                .get_mut()
                .unwrap()
                .push(hook(&mut self.app)?);
        }
        for hook in self.startup {
            runtime.cleanups.get_mut().unwrap().push(hook(&self.app)?);
        }
        Ok(Application {
            app: self.app,
            runtime: Arc::new(runtime),
        })
    }
}
struct Runtime {
    cleanups: Mutex<Vec<Cleanup>>,
    request_start: Vec<RequestHook>,
    request_end: Vec<RequestHook>,
}
impl Drop for Runtime {
    fn drop(&mut self) {
        while let Some(cleanup) = self.cleanups.get_mut().unwrap().pop() {
            drop(cleanup);
        }
    }
}
#[derive(Clone)]
pub struct Application {
    app: Nancy,
    runtime: Arc<Runtime>,
}
impl std::ops::Deref for Application {
    type Target = Nancy;
    fn deref(&self) -> &Nancy {
        &self.app
    }
}
struct RequestScope {
    info: Arc<RequestInfo>,
    runtime: Arc<Runtime>,
}
impl Drop for RequestScope {
    fn drop(&mut self) {
        for hook in self.runtime.request_end.iter().rev() {
            if hook(&self.info).is_err() {
                eprintln!("request teardown failed");
            }
        }
    }
}
impl<B: crate::RequestBody> Service<Request<B>> for Application {
    type Response = Response;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response, Infallible>> + Send>>;
    fn poll_ready(&mut self, cx: &mut TaskContext<'_>) -> Poll<Result<(), Infallible>> {
        <Nancy as Service<Request<B>>>::poll_ready(&mut self.app, cx)
    }
    fn call(&mut self, mut request: Request<B>) -> Self::Future {
        crate::dependencies::attach(&self.app, &mut request);
        let info = Arc::new(RequestInfo {
            method: request.method().clone(),
            uri: request.uri().clone(),
            headers: request.headers().clone(),
            environment: Arc::clone(&self.app.environment),
            extensions: Mutex::new(request.extensions().clone()),
        });
        let scope = RequestScope {
            info: info.clone(),
            runtime: self.runtime.clone(),
        };
        let failed = self
            .runtime
            .request_start
            .iter()
            .any(|hook| hook(&info).is_err());
        request
            .extensions_mut()
            .extend(std::mem::take(&mut *info.extensions.lock().unwrap()));
        // Keep a copy for request-end observers while dispatch sees ordinary extensions.
        *info.extensions.lock().unwrap() = request.extensions().clone();
        let future: Self::Future = if failed {
            Box::pin(std::future::ready(Ok(
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            )))
        } else {
            Box::pin(self.app.call(request))
        };
        Box::pin(async move {
            let _scope = scope;
            future.await
        })
    }
}
impl Application {
    pub async fn run(self, address: impl tokio::net::ToSocketAddrs) -> std::io::Result<()> {
        crate::serve(tokio::net::TcpListener::bind(address).await?, self).await
    }
}
impl Nancy {
    pub fn bootstrap(self) -> Bootstrapper {
        Bootstrapper {
            app: self,
            initialize: Vec::new(),
            startup: Vec::new(),
            request_start: Vec::new(),
            request_end: Vec::new(),
        }
    }
}
