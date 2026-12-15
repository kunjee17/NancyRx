#[path = "support/macro_greetings.rs"]
mod support;

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    support::application(Arc::new(AtomicUsize::new(0)))
        .run("127.0.0.1:3000")
        .await
}
