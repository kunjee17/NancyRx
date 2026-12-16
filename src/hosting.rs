use crate::{Response, TransportSecurity};
use hyper::{Request, body::Incoming, server::conn::http1};
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use std::{
    future::Future,
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, mpsc},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;
use tower::Service;

/// Metadata supplied by the listening host, independently of HTTP headers.
#[derive(Clone, Debug)]
pub struct ConnectionInfo {
    pub peer: SocketAddr,
    pub local: SocketAddr,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostError {
    TlsHandshake,
    Accept(std::io::ErrorKind),
    Connection,
    Task,
    DrainTimeout,
}
#[derive(Clone)]
pub struct Host {
    #[cfg(feature = "tls")]
    tls: Option<crate::Tls>,
    #[cfg(feature = "tls")]
    handshake_timeout: Duration,
    max_connections: usize,
    drain_timeout: Duration,
    on_error: Arc<dyn Fn(HostError) + Send + Sync>,
}
impl Default for Host {
    fn default() -> Self {
        Self {
            #[cfg(feature = "tls")]
            tls: None,
            #[cfg(feature = "tls")]
            handshake_timeout: Duration::from_secs(10),
            max_connections: 1024,
            drain_timeout: Duration::from_secs(30),
            on_error: Arc::new(|_| {}),
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct HostReport {
    /// Physical TCP connections accepted, including failed TLS handshakes.
    pub accepted: u64,
    /// Finished host tasks: HTTP connections and committed upgrade callbacks.
    pub completed: u64,
    /// Tasks still running or queued when the drain deadline expired.
    pub aborted: usize,
}
pub struct RunningHost {
    address: SocketAddr,
    stop: CancellationToken,
    task: Option<tokio::task::JoinHandle<std::io::Result<HostReport>>>,
}
impl RunningHost {
    pub fn address(&self) -> SocketAddr {
        self.address
    }
    pub fn shutdown_signal(&self) -> CancellationToken {
        self.stop.clone()
    }
    pub async fn shutdown(mut self) -> std::io::Result<HostReport> {
        self.stop.cancel();
        self.task
            .take()
            .expect("running host owns its task")
            .await
            .map_err(|_| std::io::Error::other("host task failed"))?
    }
}
impl Drop for RunningHost {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
impl Host {
    #[cfg(feature = "tls")]
    pub fn tls(mut self, config: crate::Tls) -> Self {
        self.tls = Some(config);
        self
    }
    #[cfg(feature = "tls")]
    pub fn handshake_timeout(
        mut self,
        timeout: Duration,
    ) -> Result<Self, crate::ConfigurationError> {
        if timeout.is_zero() {
            return Err(crate::ConfigurationError(
                "handshake timeout must be positive".into(),
            ));
        }
        self.handshake_timeout = timeout;
        Ok(self)
    }
    async fn transport(
        &self,
        stream: tokio::net::TcpStream,
        _stop: &CancellationToken,
    ) -> Option<Result<HostTransport, HostError>> {
        #[cfg(feature = "tls")]
        if let Some(tls) = &self.tls {
            let acceptor = tls.acceptor();
            let result = tokio::select! {
                _=_stop.cancelled()=>return None,
                result=tokio::time::timeout(self.handshake_timeout,acceptor.accept(stream))=>result,
            };
            return Some(match result {
                Ok(Ok(stream)) => {
                    let certificates = stream
                        .get_ref()
                        .1
                        .peer_certificates()
                        .map(|chain| crate::ClientCertificates::verified(chain.to_vec()));
                    Ok(HostTransport {
                        io: Box::new(stream),
                        security: TransportSecurity::Tls,
                        certificates,
                    })
                }
                _ => Err(HostError::TlsHandshake),
            });
        }
        Some(Ok(HostTransport {
            io: Box::new(stream),
            security: TransportSecurity::Plain,
            #[cfg(feature = "tls")]
            certificates: None,
        }))
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub fn max_connections(mut self, limit: usize) -> Result<Self, crate::ConfigurationError> {
        if limit == 0 || limit > Semaphore::MAX_PERMITS {
            return Err(crate::ConfigurationError("invalid connection limit".into()));
        }
        self.max_connections = limit;
        Ok(self)
    }
    pub fn drain_timeout(mut self, timeout: Duration) -> Result<Self, crate::ConfigurationError> {
        if timeout.is_zero() {
            return Err(crate::ConfigurationError(
                "drain timeout must be positive".into(),
            ));
        }
        self.drain_timeout = timeout;
        Ok(self)
    }
    pub fn on_error(mut self, callback: impl Fn(HostError) + Send + Sync + 'static) -> Self {
        self.on_error = Arc::new(callback);
        self
    }
    fn report(&self, error: HostError) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.on_error)(error)));
    }
    pub async fn start<S>(
        &self,
        address: impl tokio::net::ToSocketAddrs,
        app: S,
    ) -> std::io::Result<RunningHost>
    where
        S: Service<Request<Incoming>, Response = Response> + Clone + Send + 'static,
        S::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
        S::Future: Send,
    {
        let listener = TcpListener::bind(address).await?;
        let address = listener.local_addr()?;
        let stop = CancellationToken::new();
        let shutdown = stop.clone();
        let host = self.clone();
        let task = tokio::spawn(async move {
            host.serve_until(listener, app, async move { shutdown.cancelled().await })
                .await
        });
        Ok(RunningHost {
            address,
            stop,
            task: Some(task),
        })
    }
    pub async fn serve_until<S, F>(
        &self,
        listener: TcpListener,
        app: S,
        shutdown: F,
    ) -> std::io::Result<HostReport>
    where
        S: Service<Request<Incoming>, Response = Response> + Clone + Send + 'static,
        S::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
        S::Future: Send,
        F: Future<Output = ()> + Send,
    {
        let local = listener.local_addr()?;
        let permits = Arc::new(Semaphore::new(self.max_connections));
        let stop = CancellationToken::new();
        let mut tasks = JoinSet::new();
        let (sender, mut upgrades) = mpsc::unbounded_channel::<crate::upgrades::UpgradeJob>();
        let mut report = HostReport::default();
        let mut failure = None;
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                biased;
                _ = &mut shutdown => break,
                Some(job) = upgrades.recv() => { tasks.spawn(job); },
                done = tasks.join_next(), if !tasks.is_empty() => {
                    if done.is_some() { report.completed += 1; }
                    if done.is_some_and(|result| result.is_err()) {
                        self.report(HostError::Task);
                    }
                },
                accepted = async {
                    let permit = permits.clone().acquire_owned().await
                        .expect("host semaphore remains open");
                    listener.accept().await.map(|(stream, peer)| (stream, peer, permit))
                } => match accepted {
                    Ok((stream, peer, permit)) => {
                        report.accepted += 1;
                        let stop = stop.clone();
                        let host = self.clone();
                        let runtime = crate::upgrades::UpgradeRuntime {
                            sender: sender.clone(), stop: stop.clone(), lease: Arc::new(permit),
                        };
                        let mut app = HostService {
                            inner: app.clone(), info: ConnectionInfo { peer, local }, runtime,
                            security: TransportSecurity::Plain,
                            #[cfg(feature = "tls")]
                            certificates: None,
                        };
                        tasks.spawn(async move {
                            let transport = match host.transport(stream, &stop).await {
                                Some(Ok(transport)) => transport,
                                Some(Err(error)) => { host.report(error); return; },
                                None => return,
                            };
                            app.security = transport.security;
                            #[cfg(feature = "tls")]
                            { app.certificates = transport.certificates; }
                            let connection = http1::Builder::new()
                                .serve_connection(TokioIo::new(transport.io), TowerToHyperService::new(app))
                                .with_upgrades();
                            tokio::pin!(connection);
                            let result = tokio::select! {
                                result = &mut connection => result,
                                _ = stop.cancelled() => {
                                    connection.as_mut().graceful_shutdown();
                                    connection.await
                                }
                            };
                            if result.is_err() { host.report(HostError::Connection); }
                        });
                    },
                    Err(error) => {
                        self.report(HostError::Accept(error.kind()));
                        failure = Some(error);
                        break;
                    }
                }
            }
        }
        drop(listener);
        stop.cancel();
        let drained = tokio::time::timeout(self.drain_timeout, async {
            while !tasks.is_empty() || !upgrades.is_empty() {
                tokio::select! {
                    Some(job) = upgrades.recv() => { tasks.spawn(job); },
                    Some(done) = tasks.join_next(), if !tasks.is_empty() => {
                        report.completed += 1;
                        if done.is_err() { self.report(HostError::Task); }
                    }
                }
            }
        })
        .await;
        if drained.is_err() {
            report.aborted = tasks.len() + upgrades.len();
            self.report(HostError::DrainTimeout);
            tasks.abort_all();
            while tasks.join_next().await.is_some() {}
        }
        match failure {
            Some(error) => Err(error),
            None => Ok(report),
        }
    }
}
#[derive(Clone)]
struct HostService<S> {
    inner: S,
    info: ConnectionInfo,
    runtime: crate::upgrades::UpgradeRuntime,
    security: TransportSecurity,
    #[cfg(feature = "tls")]
    certificates: Option<crate::ClientCertificates>,
}
impl<S> Service<Request<Incoming>> for HostService<S>
where
    S: Service<Request<Incoming>, Response = Response>,
    S::Future: Send + 'static,
    S::Error: 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Response, S::Error>> + Send>>;
    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }
    fn call(&mut self, mut request: Request<Incoming>) -> Self::Future {
        request.extensions_mut().insert(self.info.clone());
        request.extensions_mut().insert(self.runtime.clone());
        request.extensions_mut().insert(self.security);
        #[cfg(feature = "tls")]
        {
            request
                .extensions_mut()
                .remove::<crate::ClientCertificates>();
            if let Some(certificates) = &self.certificates {
                request.extensions_mut().insert(certificates.clone());
            }
        }
        let future = self.inner.call(request);
        Box::pin(async move {
            let mut response = future.await?;
            crate::upgrades::commit(&mut response);
            Ok(response)
        })
    }
}
trait HostIo: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> HostIo for T {}
struct HostTransport {
    io: Box<dyn HostIo>,
    security: TransportSecurity,
    #[cfg(feature = "tls")]
    certificates: Option<crate::ClientCertificates>,
}
