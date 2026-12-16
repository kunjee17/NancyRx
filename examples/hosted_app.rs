#[path = "support/hosted_app.rs"]
mod support;
#[cfg(unix)]
fn shutdown() -> std::io::Result<impl std::future::Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {_ = terminate.recv()=>{},_ = interrupt.recv()=>{}}
    })
}
#[cfg(not(unix))]
fn shutdown() -> std::io::Result<impl std::future::Future<Output = ()>> {
    Ok(async move {
        let _ = tokio::signal::ctrl_c().await;
    })
}
#[tokio::main]
async fn main() -> Result<(), support::Error> {
    let configuration = support::Deployment::from_env()?;
    let shutdown = shutdown()?;
    support::serve(configuration, shutdown).await?;
    Ok(())
}
