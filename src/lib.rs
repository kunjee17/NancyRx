//! The first NancyRX request handler, ready to compose as a Tower service.

use std::convert::Infallible;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{ALLOW, CONTENT_TYPE};
use hyper::{Method, Request, Response, StatusCode};

/// Serve the hello-world endpoint, independently of the network transport.
pub async fn hello_world<B>(request: Request<B>) -> Result<Response<Full<Bytes>>, Infallible> {
    let (status, text) = if request.uri().path() != "/" {
        (StatusCode::NOT_FOUND, "Not found\n")
    } else if request.method() != Method::GET {
        (StatusCode::METHOD_NOT_ALLOWED, "Method not allowed\n")
    } else {
        (StatusCode::OK, "Hello, world!\n")
    };

    let mut response = Response::new(Full::new(Bytes::from_static(text.as_bytes())));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, "text/plain; charset=utf-8".parse().unwrap());
    if status == StatusCode::METHOD_NOT_ALLOWED {
        response.headers_mut().insert(ALLOW, "GET".parse().unwrap());
    }

    Ok(response)
}
