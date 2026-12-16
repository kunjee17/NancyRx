#[path = "../../../../examples/support/nancyfx_guide.rs"]
pub mod guide;
use nancyrx::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
fn cookie(response: &BrowserResponse, name: &str) -> String {
    response
        .headers
        .get_all("set-cookie")
        .iter()
        .find_map(|header| {
            let header = header.to_str().unwrap();
            header
                .starts_with(&format!("{name}="))
                .then(|| header.split(';').next().unwrap().to_owned())
        })
        .expect("expected cookie")
}
#[tokio::main]
async fn main() -> Result<(), guide::Error> {
    // Deterministic fixture material only; the runnable guide requires environment secrets.
    let crypto = Cryptography::new(KeyRing::new(
        "fixture",
        [KeyMaterial::new(
            "fixture",
            KeyBytes::from_slice(&[42; 64])?,
        )?],
    )?)?;
    let app = guide::application(
        crypto,
        true,
        |user, password| user == "alice" && password == "fixture-password",
        |token| token == "fixture-api-token",
    )?;
    let validators = release_extension::validators(app.configuration::<Validators>()?.clone())?;
    let app = app
        .validators(validators)
        .include(release_extension::module());
    let browser = Browser::new(app.clone());
    browser
        .get("/")
        .send()
        .await?
        .assert_body("Hello, NancyRx!");
    browser
        .get("/api/greet/Rust")
        .send()
        .await?
        .assert_status(StatusCode::UNAUTHORIZED);
    browser
        .get("/api/greet/Rust")
        .header("authorization", "Bearer fixture-api-token")
        .header("accept", "application/json")
        .send()
        .await?
        .assert_body(r#"{"hello":"Rust"}"#);
    browser
        .request(Method::POST, "/api/messages")
        .header("authorization", "Bearer fixture-api-token")
        .header("content-type", "application/json")
        .body(r#"{"title":""}"#)
        .send()
        .await?
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    browser
        .request(Method::POST, "/extension/payload")
        .header("content-type", "application/json")
        .body(r#"{"name":"ready"}"#)
        .send()
        .await?
        .assert_body(r#"{"name":"ready"}"#);
    browser
        .request(Method::POST, "/extension/payload")
        .header("content-type", "application/json")
        .body(r#"{"name":""}"#)
        .send()
        .await?
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    let token = browser.get("/ui/token").send().await?;
    let client = cookie(&token, "_nrx_csrf");
    let login = browser
        .request(Method::POST, "/ui/login")
        .header("cookie", &client)
        .header("x-csrf-token", token.text()?)
        .header("content-type", "application/x-www-form-urlencoded")
        .body("user=alice&password=fixture-password")
        .send()
        .await?;
    login.assert_status(StatusCode::FOUND);
    let auth = cookie(&login, "_nrx_auth");
    let cookies = format!("{client}; {auth}");
    let home = browser.get("/ui").header("cookie", &cookies).send().await?;
    home.assert_status(StatusCode::OK);
    assert!(home.text()?.contains("Hello, alice!"));
    browser
        .get("/api/greet/Rust")
        .header("cookie", &cookies)
        .send()
        .await?
        .assert_status(StatusCode::UNAUTHORIZED);
    let token = browser
        .get("/ui/token")
        .header("cookie", &cookies)
        .send()
        .await?;
    let saved = browser
        .request(Method::POST, "/ui/preferences")
        .header("cookie", &cookies)
        .header("x-csrf-token", token.text()?)
        .send()
        .await?;
    saved.assert_status(StatusCode::OK);
    let session = cookie(&saved, "_nrx_session");
    browser
        .get("/ui/preferences")
        .header("cookie", &format!("{cookies}; {session}"))
        .send()
        .await?
        .assert_body("dark");
    let host = Host::new().start("127.0.0.1:0", app).await?;
    let mut connection = tokio::net::TcpStream::connect(host.address()).await?;
    connection
        .write_all(b"GET /extension HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await?;
    let mut response = String::new();
    connection.read_to_string(&mut response).await?;
    assert!(response.starts_with("HTTP/1.1 200") && response.ends_with("external ready"));
    assert_eq!(host.shutdown().await?.aborted, 0);
    println!("Packaged API, Forms UI, external extension, validation and native HTTP host passed");
    Ok(())
}
