#[path = "support/security.rs"]
mod support;
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let encoded=zeroize::Zeroizing::new(std::env::var("NANCY_SECURITY_KEY").map_err(|_|"set NANCY_SECURITY_KEY to a persisted URL-safe unpadded Base64 key containing 64 random bytes")?);
    support::configured_application(&encoded)?
        .run("127.0.0.1:3000")
        .await?;
    Ok(())
}
