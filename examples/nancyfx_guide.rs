#[path = "support/nancyfx_guide.rs"]
mod guide;
#[tokio::main]
async fn main() -> Result<(), guide::Error> {
    let host = nancyrx::Host::new()
        .start("127.0.0.1:3000", guide::from_env()?)
        .await?;
    println!("NancyFX-to-NancyRx guide at {}", host.address());
    tokio::signal::ctrl_c().await?;
    host.shutdown().await?;
    Ok(())
}
