#![cfg(feature = "tls")]
use nancyrx::{ClientAuthentication, ClientCertificates, Context, Host, Https, Nancy, Tls, rustls};
use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, date_time_ymd,
};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName},
};
use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
struct Ca {
    issuer: Issuer<'static, KeyPair>,
    certificate: CertificateDer<'static>,
}
impl Ca {
    fn new() -> Self {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec!["test-ca".into()]).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::CrlSign,
        ];
        let certificate = params.self_signed(&key).unwrap().der().clone();
        Self {
            issuer: Issuer::new(params, key),
            certificate,
        }
    }
    fn roots(&self) -> RootCertStore {
        let mut roots = RootCertStore::empty();
        roots.add(self.certificate.clone()).unwrap();
        roots
    }
    fn issue(
        &self,
        client: bool,
        expired: bool,
    ) -> (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>) {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec!["localhost".into()]).unwrap();
        params.extended_key_usages = vec![if client {
            ExtendedKeyUsagePurpose::ClientAuth
        } else {
            ExtendedKeyUsagePurpose::ServerAuth
        }];
        if expired {
            params.not_before = date_time_ymd(2000, 1, 1);
            params.not_after = date_time_ymd(2001, 1, 1);
        }
        let certificate = params.signed_by(&key, &self.issuer).unwrap().der().clone();
        (
            vec![certificate, self.certificate.clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
    }
}
fn client(
    ca: &Ca,
    identity: Option<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>)>,
) -> tokio_rustls::TlsConnector {
    let builder = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(ca.roots());
    let config = match identity {
        Some((chain, key)) => builder.with_client_auth_cert(chain, key).unwrap(),
        None => builder.with_no_client_auth(),
    };
    Arc::new(config).into()
}
async fn connect(
    address: SocketAddr,
    connector: tokio_rustls::TlsConnector,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, Box<dyn std::error::Error + Send + Sync>> {
    Ok(connector
        .connect(
            ServerName::try_from("localhost").unwrap(),
            TcpStream::connect(address).await?,
        )
        .await?)
}
async fn request(
    address: SocketAddr,
    connector: tokio_rustls::TlsConnector,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    let mut stream = connect(address, connector).await?;
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await?;
    let mut response = String::new();
    stream.read_to_string(&mut response).await?;
    Ok(response)
}
#[tokio::test]
async fn tls_verifies_client_certificates_before_exposing_them_to_the_application() {
    let ca = Ca::new();
    let untrusted = Ca::new();
    let (chain, key) = ca.issue(false, false);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let app = Nancy::new("/")
        .require_https(Https::reject())
        .get("/", move |ctx: &Context| {
            count.fetch_add(1, Ordering::SeqCst);
            let certificates = ctx.extension::<ClientCertificates>().unwrap();
            assert!(!certificates.chain().is_empty());
            assert!(!format!("{certificates:?}").contains("CertificateDer"));
            "verified"
        });
    let host = Host::new()
        .tls(Tls::from_der(chain, key, ClientAuthentication::Required(ca.roots())).unwrap())
        .start("127.0.0.1:0", app)
        .await
        .unwrap();
    assert!(
        request(host.address(), client(&ca, Some(ca.issue(true, false))))
            .await
            .unwrap()
            .ends_with("verified")
    );
    for identity in [
        None,
        Some(untrusted.issue(true, false)),
        Some(ca.issue(true, true)),
    ] {
        let response = request(host.address(), client(&ca, identity)).await;
        assert!(response.is_err() || !response.unwrap().contains("200 OK"));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    host.shutdown().await.unwrap();
}
#[tokio::test]
async fn optional_client_auth_accepts_anonymous_clients_but_rejects_invalid_certificates() {
    let ca = Ca::new();
    let (chain, key) = ca.issue(false, false);
    let app = Nancy::new("/").get("/", |ctx: &Context| {
        if ctx.extension::<ClientCertificates>().is_some() {
            "certificate"
        } else {
            "anonymous"
        }
    });
    let host = Host::new()
        .tls(Tls::from_der(chain, key, ClientAuthentication::Optional(ca.roots())).unwrap())
        .start("127.0.0.1:0", app)
        .await
        .unwrap();
    assert!(
        request(host.address(), client(&ca, None))
            .await
            .unwrap()
            .ends_with("anonymous")
    );
    assert!(
        request(host.address(), client(&ca, Some(ca.issue(true, false))))
            .await
            .unwrap()
            .ends_with("certificate")
    );
    let bad = request(host.address(), client(&ca, Some(ca.issue(true, true)))).await;
    assert!(bad.is_err() || !bad.unwrap().contains("200 OK"));
    host.shutdown().await.unwrap();
}
#[tokio::test]
async fn tls_reload_updates_new_handshakes_and_keeps_existing_connections() {
    let ca = Ca::new();
    let (chain, key) = ca.issue(false, false);
    let config = Tls::from_der(chain, key, ClientAuthentication::Disabled).unwrap();
    let host = Host::new()
        .tls(config.clone())
        .start("127.0.0.1:0", Nancy::new("/").get("/", || "ok"))
        .await
        .unwrap();
    let first = connect(host.address(), client(&ca, None)).await.unwrap();
    let old = first.get_ref().1.peer_certificates().unwrap()[0].clone();
    let (chain, key) = ca.issue(false, false);
    config.reload(Tls::from_der(chain, key, ClientAuthentication::Disabled).unwrap());
    let second = connect(host.address(), client(&ca, None)).await.unwrap();
    assert_ne!(old, second.get_ref().1.peer_certificates().unwrap()[0]);
    assert_eq!(old, first.get_ref().1.peer_certificates().unwrap()[0]);
    drop(first);
    drop(second);
    host.shutdown().await.unwrap();
}
#[test]
fn tls_configuration_rejects_invalid_keys_roots_and_deadlines() {
    let ca = Ca::new();
    let (chain, _) = ca.issue(false, false);
    let (_, wrong) = ca.issue(false, false);
    assert!(Tls::from_der(chain, wrong, ClientAuthentication::Disabled).is_err());
    let (chain, key) = ca.issue(false, false);
    assert!(
        Tls::from_der(
            chain,
            key,
            ClientAuthentication::Required(RootCertStore::empty())
        )
        .is_err()
    );
    assert!(
        Host::new()
            .handshake_timeout(std::time::Duration::ZERO)
            .is_err()
    );
}

#[tokio::test]
async fn application_can_authorize_verified_certificate_identity() {
    let ca = Ca::new();
    let (chain, key) = ca.issue(false, false);
    let identity = ca.issue(true, false);
    let allowed = identity.0[0].clone();
    let app = Nancy::new("/")
        .authentication(nancyrx::Authentication::stateless(move |ctx| {
            let allowed = allowed.clone();
            async move {
                Ok(ctx
                    .extension::<ClientCertificates>()
                    .filter(|certs| certs.chain().first() == Some(&allowed))
                    .map(|_| nancyrx::Principal::authenticated("certificate-user")))
            }
        }))
        .requires_authentication()
        .get("/", || "authorized");
    let host = Host::new()
        .tls(Tls::from_der(chain, key, ClientAuthentication::Optional(ca.roots())).unwrap())
        .start("127.0.0.1:0", app)
        .await
        .unwrap();
    assert!(
        request(host.address(), client(&ca, Some(identity)))
            .await
            .unwrap()
            .ends_with("authorized")
    );
    assert!(
        request(host.address(), client(&ca, None))
            .await
            .unwrap()
            .contains("401 Unauthorized")
    );
    assert!(
        request(host.address(), client(&ca, Some(ca.issue(true, false))))
            .await
            .unwrap()
            .contains("401 Unauthorized")
    );
    host.shutdown().await.unwrap();
}
#[tokio::test]
async fn idle_tls_handshakes_time_out_and_shutdown_cancels_them() {
    use std::time::Duration;
    let ca = Ca::new();
    let (chain, key) = ca.issue(false, false);
    let observed = Arc::new(tokio::sync::Notify::new());
    let notify = observed.clone();
    let host = Host::new()
        .tls(Tls::from_der(chain, key, ClientAuthentication::Disabled).unwrap())
        .handshake_timeout(Duration::from_millis(30))
        .unwrap()
        .on_error(move |error| {
            assert_eq!(error, nancyrx::HostError::TlsHandshake);
            notify.notify_one();
        })
        .start("127.0.0.1:0", Nancy::new("/"))
        .await
        .unwrap();
    let idle = TcpStream::connect(host.address()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), observed.notified())
        .await
        .unwrap();
    drop(idle);
    let second = TcpStream::connect(host.address()).await.unwrap();
    let report = host.shutdown().await.unwrap();
    assert_eq!(report.aborted, 0);
    drop(second);
}
