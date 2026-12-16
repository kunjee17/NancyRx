use crate::{Context, RequestError, Response, StatusCode};
use hyper::upgrade::{OnUpgrade, Upgraded};
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
use tokio::sync::{OwnedSemaphorePermit, mpsc::UnboundedSender};
use tokio_util::sync::CancellationToken;
pub(crate) type UpgradeJob = Pin<Box<dyn Future<Output = ()> + Send>>;
#[derive(Clone)]
pub(crate) struct UpgradeRuntime {
    pub sender: UnboundedSender<UpgradeJob>,
    pub stop: CancellationToken,
    pub lease: Arc<OwnedSemaphorePermit>,
}
#[derive(Clone)]
struct PendingUpgrade(Arc<Mutex<Option<UpgradeSubmission>>>);
struct UpgradeSubmission {
    sender: UnboundedSender<UpgradeJob>,
    job: UpgradeJob,
}
impl Context<'_> {
    /// Defer ownership transfer until the final HTTP response is selected by the host.
    /// The callback is tracked by the host and receives its shutdown signal.
    pub fn upgrade<F, Fut>(
        &self,
        mut response: Response,
        callback: F,
    ) -> Result<Response, RequestError>
    where
        F: FnOnce(Upgraded, CancellationToken) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        if response.status() != StatusCode::SWITCHING_PROTOCOLS
            || self.version() != http::Version::HTTP_11
        {
            return Err(crate::security::request_error(
                "upgrade_requires_101",
                StatusCode::BAD_REQUEST,
            ));
        }
        let runtime = self.extension::<UpgradeRuntime>().ok_or_else(|| {
            crate::security::request_error("host_upgrades_unavailable", StatusCode::NOT_IMPLEMENTED)
        })?;
        let pending = self.extension::<OnUpgrade>().ok_or_else(|| {
            crate::security::request_error("host_upgrades_unavailable", StatusCode::NOT_IMPLEMENTED)
        })?;
        let stop = runtime.stop;
        let lease = runtime.lease;
        let job: UpgradeJob = Box::pin(async move {
            let _lease = lease;
            let upgraded = tokio::select! {_ = stop.cancelled()=>return,result=pending=>match result{Ok(upgraded)=>upgraded,Err(_)=>return}};
            callback(upgraded, stop).await;
        });
        response
            .extensions_mut()
            .insert(PendingUpgrade(Arc::new(Mutex::new(Some(
                UpgradeSubmission {
                    sender: runtime.sender,
                    job,
                },
            )))));
        Ok(response)
    }
}
pub(crate) fn commit(response: &mut Response) {
    if let Some(pending) = response.extensions_mut().remove::<PendingUpgrade>()
        && response.status() == StatusCode::SWITCHING_PROTOCOLS
        && let Some(UpgradeSubmission { sender, job }) = pending
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    {
        let _ = sender.send(job);
    }
}
