use crate::ConfigurationError;
use rustls::{
    RootCertStore, ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer},
    server::WebPkiClientVerifier,
};
use std::sync::{Arc, RwLock};
pub use tokio_rustls::rustls;

pub enum ClientAuthentication {
    Disabled,
    Optional(RootCertStore),
    Required(RootCertStore),
}
#[derive(Clone)]
pub struct Tls {
    config: Arc<RwLock<Arc<ServerConfig>>>,
}
impl Tls {
    pub fn from_der(
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
        clients: ClientAuthentication,
    ) -> Result<Self, ConfigurationError> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let builder = ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|_| invalid())?;
        let verifier = match clients {
            ClientAuthentication::Disabled => WebPkiClientVerifier::no_client_auth(),
            ClientAuthentication::Optional(roots) => {
                WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                    .allow_unauthenticated()
                    .build()
                    .map_err(|_| invalid())?
            }
            ClientAuthentication::Required(roots) => {
                WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                    .build()
                    .map_err(|_| invalid())?
            }
        };
        let config = builder
            .with_client_cert_verifier(verifier)
            .with_single_cert(chain, key)
            .map_err(|_| invalid())?;
        Ok(Self::from_config(config))
    }
    /// Advanced host-owned verification and certificate resolver configuration.
    pub fn from_config(mut config: ServerConfig) -> Self {
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Self {
            config: Arc::new(RwLock::new(Arc::new(config))),
        }
    }
    /// Atomic replacement affects new handshakes; established connections retain their configuration.
    pub fn reload(&self, replacement: Tls) {
        let config = replacement
            .config
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        *self
            .config
            .write()
            .unwrap_or_else(|error| error.into_inner()) = config;
    }
    pub(crate) fn acceptor(&self) -> tokio_rustls::TlsAcceptor {
        self.config
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
            .into()
    }
}
fn invalid() -> ConfigurationError {
    ConfigurationError("invalid TLS certificate, key, or trust configuration".into())
}
#[derive(Clone)]
pub struct ClientCertificates(Arc<Vec<CertificateDer<'static>>>);
impl ClientCertificates {
    pub fn chain(&self) -> &[CertificateDer<'static>] {
        &self.0
    }
    pub(crate) fn verified(chain: Vec<CertificateDer<'static>>) -> Self {
        Self(Arc::new(chain))
    }
}
impl std::fmt::Debug for ClientCertificates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientCertificates")
            .field("count", &self.0.len())
            .finish_non_exhaustive()
    }
}
