#[path = "support/localized_assets.rs"]
mod support;
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    support::application()?.run("127.0.0.1:3000").await?;
    Ok(())
}
