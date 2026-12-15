use nancyrx::nancy;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    nancy! {
        "/" {
            get "/" => "Hello, world!\n";
        }
    }
    .run("127.0.0.1:3000")
    .await
}
