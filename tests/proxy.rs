use nancyrx::{
    Browser, ConnectionInfo, Context, ExternalRequest, Https, Nancy, RouteConfiguration,
    StatusCode, TrustedProxies,
};
fn info(peer: &str) -> ConnectionInfo {
    ConnectionInfo {
        peer: peer.parse().unwrap(),
        local: "127.0.0.1:3000".parse().unwrap(),
    }
}
fn app() -> Nancy {
    Nancy::new("/")
        .trusted_proxies(TrustedProxies::new(["10.0.0.0/8", "2001:db8:1::/48"]).unwrap())
        .routing_config(RouteConfiguration {
            application_base: "/app".into(),
            ..Default::default()
        })
        .get("/", |ctx: &Context| {
            let request = ctx.extension::<ExternalRequest>();
            request
                .map(|request| {
                    format!(
                        "{}|{}|{}|{}",
                        request.client,
                        request.direct_peer,
                        request.scheme,
                        ctx.external_url("~/next").unwrap_or_else(|_| "none".into())
                    )
                })
                .unwrap_or_else(|| {
                    format!(
                        "direct:{}",
                        ctx.client_ip().map(|ip| ip.to_string()).unwrap_or_default()
                    )
                })
        })
        .include(
            Nancy::new("/secure")
                .require_https(Https::redirect("public.test").unwrap())
                .get("/", || "secure"),
        )
}
#[tokio::test]
async fn only_configured_direct_peers_can_assert_external_metadata() {
    let browser = Browser::new(app());
    browser
        .get("/app/")
        .extension(info("192.0.2.2:1234"))
        .header("forwarded", "for=198.51.100.1;proto=https;host=evil.test")
        .send()
        .await
        .unwrap()
        .assert_body("direct:192.0.2.2");
    browser
        .get("/app/")
        .header("forwarded", "for=198.51.100.1;proto=https;host=evil.test")
        .send()
        .await
        .unwrap()
        .assert_body("direct:");
    browser
        .get("/app/secure")
        .extension(info("192.0.2.2:1234"))
        .header("x-forwarded-proto", "https")
        .header("x-forwarded-for", "198.51.100.1")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::FOUND);
    browser
        .get("/app/secure")
        .extension(info("10.0.0.2:1234"))
        .header("x-forwarded-proto", "https")
        .header("x-forwarded-for", "198.51.100.1")
        .send()
        .await
        .unwrap()
        .assert_body("secure");
}
#[tokio::test]
async fn forwarded_trust_walk_stops_at_first_untrusted_hop_and_preserves_original_peer() {
    let browser = Browser::new(app());
    let header = "for=203.0.113.99;proto=http;host=evil.test, for=198.51.100.1;proto=https;host=public.test, for=10.0.0.1;proto=http;host=internal.test";
    browser
        .get("/app/")
        .extension(info("10.0.0.2:1234"))
        .header("forwarded", header)
        .send()
        .await
        .unwrap()
        .assert_body("198.51.100.1|10.0.0.2:1234|https|https://public.test/app/next");
    browser
        .get("/app/")
        .extension(info("[2001:db8:1::1]:1234"))
        .header(
            "forwarded",
            "for=\"[2001:db8:2::1]:4567\";proto=https;host=\"public.test:8443\"",
        )
        .send()
        .await
        .unwrap()
        .assert_body("2001:db8:2::1|[2001:db8:1::1]:1234|https|https://public.test:8443/app/next");
}
#[tokio::test]
async fn forwarded_precedence_and_x_forwarded_cardinality_are_explicit() {
    let browser = Browser::new(app());
    browser
        .get("/app/")
        .extension(info("10.0.0.2:1234"))
        .header("forwarded", "for=198.51.100.1;proto=https;host=public.test")
        .header("x-forwarded-for", "203.0.113.1")
        .header("x-forwarded-proto", "http")
        .send()
        .await
        .unwrap()
        .assert_body("198.51.100.1|10.0.0.2:1234|https|https://public.test/app/next");
    browser
        .get("/app/")
        .extension(info("10.0.0.2:1234"))
        .header("x-forwarded-for", "198.51.100.1,10.0.0.1")
        .header("x-forwarded-proto", "https,http")
        .header("x-forwarded-host", "public.test,internal.test")
        .send()
        .await
        .unwrap()
        .assert_body("198.51.100.1|10.0.0.2:1234|https|https://public.test/app/next");
    browser
        .get("/app/")
        .extension(info("10.0.0.2:1234"))
        .header("x-forwarded-for", "198.51.100.1,10.0.0.1")
        .header("x-forwarded-proto", "https")
        .header("x-forwarded-host", "public.test")
        .send()
        .await
        .unwrap()
        .assert_body("198.51.100.1|10.0.0.2:1234|https|https://public.test/app/next");
}
#[tokio::test]
async fn malformed_or_ambiguous_trusted_headers_fail_without_echoing_values() {
    let browser = Browser::new(app());
    for header in [
        "for=unknown;proto=https",
        "for=198.51.100.1;proto=ftp",
        "for=198.51.100.1;for=203.0.113.1",
        "for=\"unterminated",
        "for=198.51.100.1;host=\"evil@public.test\"",
        "for=198.51.100.1;host=\"public.test:99999\"",
        "proto=https",
        "for=198.51.100.1,,for=10.0.0.1",
    ] {
        browser
            .get("/app/")
            .extension(info("10.0.0.2:1234"))
            .header("forwarded", header)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::BAD_REQUEST)
            .assert_body("");
    }
    browser
        .get("/app/")
        .extension(info("10.0.0.2:1234"))
        .header("x-forwarded-for", "198.51.100.1")
        .header("x-forwarded-proto", "https,http")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    assert!(TrustedProxies::new(["bad-network"]).is_err());
    assert!(
        TrustedProxies::new(["127.0.0.1"])
            .unwrap()
            .max_hops(0)
            .is_err()
    );
}

#[tokio::test]
async fn quoted_ipv6_without_port_and_case_insensitive_scheme_are_supported() {
    Browser::new(app())
        .get("/app/")
        .extension(info("10.0.0.2:1234"))
        .header(
            "forwarded",
            "for=\"[2001:db8:2::1]\";proto=HTTPS;host=public.test",
        )
        .send()
        .await
        .unwrap()
        .assert_body("2001:db8:2::1|10.0.0.2:1234|https|https://public.test/app/next");
}

#[tokio::test]
async fn proxy_metadata_bounds_and_quoted_extensions_do_not_change_selected_identity() {
    let browser = Browser::new(app());
    browser
        .get("/app/")
        .extension(info("10.0.0.2:1234"))
        .header(
            "forwarded",
            r#"for=198.51.100.1;proto=https;host=public.test;extra="escaped\";comma,value""#,
        )
        .send()
        .await
        .unwrap()
        .assert_body("198.51.100.1|10.0.0.2:1234|https|https://public.test/app/next");
    for header in [
        "for=198.51.100.1".repeat(600),
        vec!["for=10.0.0.1"; 17].join(","),
    ] {
        browser
            .get("/app/")
            .extension(info("10.0.0.2:1234"))
            .header("forwarded", &header)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::BAD_REQUEST);
    }
}
