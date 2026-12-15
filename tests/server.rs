use std::io::{Read, Write};
use std::time::Duration;

use nancyrx::{Nancy, Response, serve};
use tokio::net::TcpListener;
use tower::ServiceBuilder;

#[tokio::test]
async fn the_native_host_serves_composed_modules_and_tower_middleware() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let module = Nancy::new("/").include(Nancy::new("/api").get("/hello", || "Hello, world!\n"));
    let app = ServiceBuilder::new()
        .map_response(|mut response: Response| {
            response
                .headers_mut()
                .insert("x-middleware", "tower".parse().unwrap());
            response
        })
        .service(module);
    let server = tokio::spawn(serve(listener, app));

    let response = tokio::task::spawn_blocking(move || {
        let mut stream =
            std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(b"GET /api/hello HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    })
    .await;

    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
    let response = response.unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(response.contains("content-type: text/plain; charset=utf-8\r\n"));
    assert!(response.contains("x-middleware: tower\r\n"));
    assert!(response.ends_with("\r\n\r\nHello, world!\n"));
}

#[tokio::test]
async fn run_reports_a_port_that_is_already_in_use() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let error = Nancy::new("/").run(address).await.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
}
