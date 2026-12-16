use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use nancyrx::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn key(id: &str, byte: u8) -> KeyMaterial {
    KeyMaterial::new(id, KeyBytes::from_slice(&[byte; 64]).unwrap()).unwrap()
}
fn crypto() -> Cryptography {
    Cryptography::new(KeyRing::new("one", [key("one", 42)]).unwrap()).unwrap()
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn aes_gcm_and_hmac_match_published_vectors() {
    // NIST GCM test case 14: AES-256, zero key/IV/plaintext, empty AAD.
    let aes = AesGcmEncryption::new(&[0; 32]).unwrap();
    let value = aes.seal([0; 12], &[], &[0; 16]).unwrap();
    assert_eq!(
        hex(&value),
        "cea7403d4d606b6e074ec5d3baf39d18d0d1c8a799996bf0265b98b5d48ab919"
    );
    assert_eq!(aes.open([0; 12], &[], &value).unwrap(), [0; 16]);
    // RFC 4231, test case 1.
    let mac = Sha256Hmac::new(&[0x0b; 20]).unwrap();
    let tag = mac.sign(b"Hi There");
    assert_eq!(
        hex(&tag),
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
    );
    assert!(mac.verify(b"Hi There", &tag));
    assert!(!mac.verify(b"Hi There!", &tag));
    assert!(!mac.verify(b"Hi There", &tag[..31]));
    assert!(AesGcmEncryption::new(&[0; 16]).is_err());
    assert!(Sha256Hmac::new(&[]).is_err());
}
#[test]
fn protected_values_bind_purpose_key_and_frame_and_survive_restart() {
    let crypto = crypto();
    let value = crypto.protect("test", b"private").unwrap();
    assert_ne!(value, crypto.protect("test", b"private").unwrap());
    assert_eq!(
        crate::crypto().unprotect("test", &value).unwrap(),
        b"private"
    );
    assert!(crypto.unprotect("other", &value).is_err());
    let rotated =
        Cryptography::new(KeyRing::new("two", [key("one", 42), key("two", 43)]).unwrap()).unwrap();
    assert_eq!(rotated.unprotect("test", &value).unwrap(), b"private");
    assert!(
        crypto
            .unprotect("test", &rotated.protect("test", b"private").unwrap())
            .is_err()
    );
    let wrong = Cryptography::new(KeyRing::new("one", [key("one", 43)]).unwrap()).unwrap();
    assert!(wrong.unprotect("test", &value).is_err());
    let bytes = URL_SAFE_NO_PAD.decode(&value).unwrap();
    for index in 0..bytes.len() {
        let mut changed = bytes.clone();
        changed[index] ^= 1;
        assert!(
            crypto
                .unprotect("test", &URL_SAFE_NO_PAD.encode(changed))
                .is_err()
        );
    }
    for length in 0..bytes.len() {
        assert!(
            crypto
                .unprotect("test", &URL_SAFE_NO_PAD.encode(&bytes[..length]))
                .is_err()
        );
    }
    assert!(crypto.protect("x", &vec![0; 16385]).is_err());
    assert!(crypto.unprotect("x", &"x".repeat(32769)).is_err());
    assert!(crypto.unprotect("x", "%%%!").is_err());
    assert!(crypto.protect("\n", b"x").is_err());
}
#[test]
fn host_keys_and_provider_boundaries_are_explicit() {
    let first = SystemKeyGenerator.generate().unwrap();
    let second = SystemKeyGenerator.generate().unwrap();
    assert_ne!(first.expose(), second.expose());
    assert_eq!(format!("{first:?}"), "KeyBytes(<redacted>)");
    assert!(KeyBytes::from_slice(&[]).is_err());
    assert!(KeyRing::new("missing", []).is_err());
    assert!(KeyRing::new("one", [key("one", 1), key("one", 2)]).is_err());
    assert!(KeyMaterial::new("bad/id", first).is_err());
    let passthrough =
        KeyMaterial::with_providers("one", NoEncryption, Sha256Hmac::new(&[0; 32]).unwrap())
            .unwrap();
    assert!(Cryptography::new(KeyRing::new("one", [passthrough]).unwrap()).is_err());
    assert_eq!(NoEncryption.open([0; 12], b"", b"x").unwrap(), b"x");
    assert_eq!(NoEncryption.seal([0; 12], b"", b"x").unwrap(), b"x");
    let material = key("one", 42);
    assert_eq!(material.id(), "one");
    assert!(
        material
            .authentication()
            .verify(b"x", &material.authentication().sign(b"x"))
    );
}
#[test]
fn principals_follow_primary_identity_and_claims_across_identities() {
    let principal = Principal::new([
        Identity::anonymous().claim("a", "b"),
        Identity::authenticated("other", "secret")
            .with_claim(Claim::new("role", "admin").issuer("app")),
    ]);
    assert!(!principal.is_authenticated());
    assert_eq!(principal.identities().count(), 2);
    assert!(principal.has_claim(|claim| claim.kind == "role"));
    assert!(!Authorization::authenticated().allows(&principal));
    let user = Principal::authenticated("secret")
        .claim("role", "admin")
        .with_domain(42u32);
    assert_eq!(*user.domain::<u32>().unwrap(), 42);
    assert!(user.domain::<String>().is_none());
    assert!(Authorization::all_claims([]).allows(&user));
    assert!(!Authorization::any_claim([]).allows(&user));
    let policy = Authorization::all_claims([ClaimRequirement::is("role", "admin")])
        .and(Authorization::predicate(|p| p.subject() == Some("secret")));
    assert!(policy.allows(&user));
    assert!(!policy.allows(&Principal::anonymous()));
    assert!(Authorization::any_claim([ClaimRequirement::new(|c| c.kind == "role")]).allows(&user));
    assert!(!format!("{user:?} {:?}", Claim::new("password", "secret")).contains("secret"));
    assert!(!Identity::authenticated("", "x").is_authenticated());
}
#[tokio::test]
async fn module_and_route_guards_prevent_side_effects_and_keep_public_routes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let copy = calls.clone();
    let module = Nancy::new("/private")
        .get("/", move || {
            copy.fetch_add(1, Ordering::SeqCst);
            "private"
        })
        .get("/public", || "public")
        .authorize(Authorization::all_claims([ClaimRequirement::is(
            "role", "admin",
        )]))
        .authorize_route(Method::GET, "/public", Authorization::anonymous())
        .unwrap();
    assert!(
        module
            .clone()
            .authorize_route(Method::GET, "/missing", Authorization::anonymous())
            .is_err()
    );
    let browser = Browser::new(Nancy::new("/").include(module));
    browser
        .get("/private")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    browser
        .get("/private")
        .extension(Principal::authenticated("u"))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    browser
        .get("/private")
        .extension(Principal::authenticated("u").claim("role", "admin"))
        .send()
        .await
        .unwrap()
        .assert_body("private")
        .assert_header("cache-control", "no-store");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    browser
        .get("/private/public")
        .send()
        .await
        .unwrap()
        .assert_body("public");
}
#[tokio::test]
async fn cookies_round_trip_and_preserve_independent_headers() {
    let mut settings = CookieSettings::new("example");
    settings.path = "/app".into();
    settings.domain = Some("example.test".into());
    settings.same_site = SameSite::Strict;
    let header = settings.header("hello; café", Some(60)).unwrap();
    let text = header.to_str().unwrap();
    for value in [
        "Path=/app",
        "Domain=example.test",
        "Secure",
        "HttpOnly",
        "SameSite=Strict",
        "Max-Age=60",
    ] {
        assert!(text.contains(value), "{text}");
    }
    let app = Nancy::new("/").get("/", move |ctx: &Context| -> Result<String, SecurityError> {
        assert_eq!(ctx.cookies()?.iter().count(), 2);
        ctx.set_cookie(&settings, "one", Some(60))?;
        ctx.delete_cookie(&CookieSettings::new("old"))?;
        Ok(format!(
            "{}:{}",
            ctx.cookie("encoded")?.unwrap(),
            ctx.cookie("empty")?.unwrap()
        ))
    });
    let response = Browser::new(app)
        .get("/")
        .header("cookie", "encoded=hello%3B%20caf%C3%A9; empty=")
        .send()
        .await
        .unwrap();
    response.assert_body("hello; café:");
    assert_eq!(response.headers.get_all("set-cookie").iter().count(), 2);
    assert!(
        response
            .headers
            .get_all("set-cookie")
            .iter()
            .any(|v| v.to_str().unwrap().contains("Max-Age=0"))
    );
}
#[tokio::test]
async fn malformed_duplicates_and_cookie_injection_fail_closed() {
    let browser = Browser::new(Nancy::new("/").get("/", |ctx: &Context| {
        ctx.cookie("x").map(|v| v.unwrap_or_default())
    }));
    for value in ["x=1; x=2", "not-a-cookie", "x=%0D%0Ainjected"] {
        browser
            .get("/")
            .header("cookie", value)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
            .assert_body("");
    }
    for name in ["", "bad name", "x\r\ny", "x;y"] {
        assert!(CookieSettings::new(name).header("x", None).is_err());
    }
    let mut settings = CookieSettings::new("x");
    settings.path = "/x; Secure".into();
    assert!(settings.validate().is_err());
    settings.path = "/".into();
    settings.domain = Some("x; y".into());
    assert!(settings.validate().is_err());
    settings.domain = None;
    settings.secure = false;
    settings.same_site = SameSite::None;
    assert!(settings.validate().is_err());
    assert!(CookieSettings::new("x").header("\r\nx", None).is_err());
    assert!(
        CookieSettings::new("x")
            .header(&"x".repeat(3801), None)
            .is_err()
    );
    let mut settings = CookieSettings::new("__Host-x");
    settings.domain = Some("example.com".into());
    assert!(settings.validate().is_err());
}
#[tokio::test]
async fn https_uses_verified_transport_and_canonical_authority_before_auth() {
    let app = Nancy::new("/")
        .get("/", || "secure")
        .requires_authentication()
        .require_https(Https::redirect("example.test:8443").unwrap());
    let browser = Browser::new(app);
    browser
        .get("/?a=b")
        .header("host", "evil.test")
        .header("x-forwarded-proto", "https")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FOUND)
        .assert_header("location", "https://example.test:8443/?a=b");
    browser
        .get("/")
        .secure()
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    browser
        .get("/")
        .secure()
        .extension(Principal::authenticated("u"))
        .send()
        .await
        .unwrap()
        .assert_body("secure");
    let browser = Browser::new(
        Nancy::new("/")
            .post("/", || "bad")
            .global_https(Https::redirect("example.test").unwrap()),
    );
    browser
        .request(Method::POST, "/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FORBIDDEN);
    for host in ["", "evil@host", "host/path", "host\r\n", "https://host"] {
        assert!(Https::redirect(host).is_err(), "{host}");
    }
    Browser::new(
        Nancy::new("/")
            .get("/", || "bad")
            .require_https(Https::reject()),
    )
    .get("/")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::FORBIDDEN);
}
