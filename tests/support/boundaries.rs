use hyper::{Request, body::Bytes};
use nancyrx::{
    ConnectionInfo, Context, Cryptography, Environment, Favicon, Json, KeyBytes, KeyMaterial,
    KeyRing, MultipartConfiguration, Nancy, StaticContent, TransportConfiguration, TrustedProxies,
};
use tower::ServiceExt;

pub struct BoundaryHarness {
    runtime: tokio::runtime::Runtime,
    app: Nancy,
    crypto: Cryptography,
}
impl BoundaryHarness {
    pub fn new() -> Self {
        let environment = Environment::builder()
            .replace(TransportConfiguration {
                max_body_bytes: 8192,
            })
            .unwrap()
            .replace(MultipartConfiguration {
                max_body_bytes: 8192,
                max_parts: 16,
                max_file_bytes: 4096,
                max_field_bytes: 4096,
            })
            .unwrap()
            .build()
            .unwrap();
        let assets = StaticContent::empty()
            .favicon(Favicon::Disabled)
            .embedded(
                "/assets",
                [("inside.txt".into(), Bytes::from_static(b"inside"))],
            )
            .unwrap();
        let app = Nancy::new("/")
            .environment(environment)
            .unwrap()
            .static_content(assets)
            .unwrap()
            .trusted_proxies(TrustedProxies::new(["10.0.0.0/8"]).unwrap())
            .get("/capture/{value}", |ctx: &Context| {
                ctx.params["value"].clone()
            })
            .post("/json", |ctx: &Context| {
                ctx.bind::<serde_json::Value>().map(Json)
            })
            .get("/media", || {
                nancyrx::negotiate(serde_json::json!({"ok":true}))
            })
            .post_async("/multipart", |ctx: Context<'static>| async move {
                ctx.multipart()
                    .await
                    .map(|data| format!("{}:{}", data.fields.iter().count(), data.files.len()))
            })
            .get("/proxy", |ctx: &Context| {
                ctx.client_ip().map(|ip| ip.to_string()).unwrap_or_default()
            });
        Self {
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
            app,
            crypto: Cryptography::new(
                KeyRing::new(
                    "fuzz",
                    [KeyMaterial::new("fuzz", KeyBytes::from_slice(&[7; 64]).unwrap()).unwrap()],
                )
                .unwrap(),
            )
            .unwrap(),
        }
    }
    pub fn capture(&self, value: &str) -> String {
        let uri = format!(
            "http://localhost/capture/{}",
            nancyrx::encode_component(value)
        );
        let request = Request::builder().uri(uri).body(Bytes::new()).unwrap();
        self.runtime.block_on(async {
            let response = self.app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), 200, "capture round-trip contract");
            let response = nancyrx::materialize(response, 16384).await.unwrap();
            use http_body_util::BodyExt;
            String::from_utf8(
                response
                    .into_body()
                    .collect()
                    .await
                    .unwrap()
                    .to_bytes()
                    .to_vec(),
            )
            .unwrap()
        })
    }
    fn request(&self, method: &str, path: &str, header: Option<(&str, &[u8])>, body: &[u8]) {
        let mut builder = Request::builder()
            .method(method)
            .uri(format!("http://localhost{path}"));
        if let Some((name, value)) = header {
            let Ok(value) = http::HeaderValue::from_bytes(value) else {
                return;
            };
            builder = builder.header(name, value);
        }
        let Ok(mut request) = builder.body(Bytes::copy_from_slice(body)) else {
            return;
        };
        request.extensions_mut().insert(ConnectionInfo {
            peer: "10.0.0.2:1234".parse().unwrap(),
            local: "127.0.0.1:3000".parse().unwrap(),
        });
        self.runtime.block_on(async {
            let response = self.app.clone().oneshot(request).await.unwrap();
            assert!(
                !response.status().is_server_error(),
                "unexpected server failure in parser/path/media/multipart/proxy boundary"
            );
            let _ = nancyrx::materialize(response, 65536)
                .await
                .expect("bounded response");
        });
    }
    pub fn exercise(&self, data: &[u8]) {
        if data.is_empty() || data.len() > 4096 {
            return;
        }
        let payload = &data[1..];
        match data[0] % 6 {
            0 => {
                let value = String::from_utf8_lossy(payload);
                self.request(
                    "GET",
                    &format!("/capture/{}", nancyrx::encode_component(&value)),
                    None,
                    &[],
                );
                self.request("GET", &format!("/assets/{value}"), None, &[]);
            }
            1 => self.request(
                "POST",
                "/json",
                Some(("content-type", b"application/json")),
                payload,
            ),
            2 => self.request("GET", "/media", Some(("accept", payload)), &[]),
            3 => self.request(
                "POST",
                "/multipart",
                Some(("content-type", b"multipart/form-data; boundary=boundary")),
                payload,
            ),
            4 => {
                let supplied = String::from_utf8_lossy(payload);
                let _ = self.crypto.unprotect("fuzz", &supplied);
                let plaintext = &payload[..payload.len().min(512)];
                let token = self.crypto.protect("fuzz", plaintext).unwrap();
                assert_eq!(self.crypto.unprotect("fuzz", &token).unwrap(), plaintext);
                assert!(self.crypto.unprotect("wrong-purpose", &token).is_err());
                let mut corrupted = token.into_bytes();
                let index = corrupted.len() / 2;
                corrupted[index] ^= 1;
                assert!(
                    self.crypto
                        .unprotect("fuzz", std::str::from_utf8(&corrupted).unwrap())
                        .is_err()
                );
            }
            5 => self.request("GET", "/proxy", Some(("forwarded", payload)), &[]),
            _ => unreachable!(),
        }
    }
}

impl Default for BoundaryHarness {
    fn default() -> Self {
        Self::new()
    }
}
