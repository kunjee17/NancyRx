use std::convert::Infallible;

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
pub async fn serve<S>(listener: TcpListener, app: S) -> std::io::Result<()>
where
    S: Service<Request<Incoming>, Response = Response, Error = Infallible> + Clone + Send + 'static,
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
