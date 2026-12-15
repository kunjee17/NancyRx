use nancyrx::Nancy;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    Nancy::new("/")
        .get("/", || "Hello, world!\n")
        .run("127.0.0.1:3000")
        .await
}
