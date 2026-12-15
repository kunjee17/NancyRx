use hyper::Request;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use tokio::net::TcpListener;
use tower::Service;

use crate::Response;

/// Serve a module or compatible Tower middleware stack on an existing listener.
///
/// This native HTTP/1 prototype accepts connections until the future is dropped
/// or the listener fails. It does not yet implement graceful connection draining.
/// Each cloned service is polled for readiness by the Tower/Hyper adapter.
/// Middleware may fail with an error convertible to a boxed thread-safe error;
/// that error terminates its connection rather than creating an HTTP response.
pub async fn serve<S>(listener: TcpListener, app: S) -> std::io::Result<()>
where
    S: Service<Request<Incoming>, Response = Response> + Clone + Send + 'static,
    S::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    S::Future: Send,
{
    loop {
        let (stream, peer) = listener.accept().await?;
        let service = TowerToHyperService::new(app.clone());

        tokio::spawn(async move {
            if let Err(error) = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await
            {
                eprintln!("Connection from {peer} failed: {error}");
            }
        });
    }
}
