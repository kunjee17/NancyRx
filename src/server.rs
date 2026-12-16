use hyper::Request;
use hyper::body::Incoming;
use tokio::net::TcpListener;
use tower::Service;

use crate::Response;

/// Serve a Tower application with the default host limits. Drop cancels its connections.
/// Use Host::serve_until or Host::start for explicit graceful shutdown.
pub async fn serve<S>(listener: TcpListener, app: S) -> std::io::Result<()>
where
    S: Service<Request<Incoming>, Response = Response> + Clone + Send + 'static,
    S::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    S::Future: Send,
{
    crate::Host::new()
        .serve_until(listener, app, std::future::pending())
        .await
        .map(|_| ())
}
