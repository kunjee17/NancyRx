use nancyrx::{Nancy, Response, serve};
use tokio::net::TcpListener;
use tower::ServiceBuilder;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let app = ServiceBuilder::new()
        .map_response(|mut response: Response| {
            response
                .headers_mut()
                .insert("x-framework", "nancyrx".parse().unwrap());
            response
        })
        .service(Nancy::new("/").get("/", || "Hello, world!\n"));
    let listener = TcpListener::bind("127.0.0.1:3000").await?;
    serve(listener, app).await
}
