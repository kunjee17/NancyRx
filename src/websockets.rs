use crate::{ConfigurationError, Context, RequestError, Response, StatusCode, TransportSecurity};
use hyper_util::rt::TokioIo;
use std::future::Future;
pub use tokio_tungstenite::tungstenite::Message as WebSocketMessage;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        handshake::server::create_response_with_body,
        protocol::{Role, WebSocketConfig},
    },
};
use tokio_util::sync::CancellationToken;
pub type WebSocket = WebSocketStream<TokioIo<hyper::upgrade::Upgraded>>;
#[derive(Clone, Debug)]
pub struct WebSocketOptions {
    message_size: usize,
    frame_size: usize,
    origins: Vec<Origin>,
    protocols: Vec<String>,
}
impl Default for WebSocketOptions {
    fn default() -> Self {
        Self {
            message_size: 1024 * 1024,
            frame_size: 64 * 1024,
            origins: vec![],
            protocols: vec![],
        }
    }
}
impl WebSocketOptions {
    pub fn limits(mut self, message: usize, frame: usize) -> Result<Self, ConfigurationError> {
        if message == 0 || message > 64 * 1024 * 1024 || frame == 0 || frame > message {
            return Err(ConfigurationError("invalid WebSocket limits".into()));
        }
        self.message_size = message;
        self.frame_size = frame;
        Ok(self)
    }
    pub fn allowed_origins(
        mut self,
        origins: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, ConfigurationError> {
        self.origins = origins
            .into_iter()
            .map(|value| {
                Origin::parse(value.as_ref())
                    .map_err(|_| ConfigurationError("invalid WebSocket origin".into()))
            })
            .collect::<Result<_, _>>()?;
        if self.origins.len() > 32 {
            return Err(ConfigurationError("too many WebSocket origins".into()));
        }
        Ok(self)
    }
    pub fn subprotocols(
        mut self,
        protocols: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, ConfigurationError> {
        let protocols: Vec<String> = protocols.into_iter().map(Into::into).collect();
        if protocols.len() > 16 || protocols.iter().any(|value| !token(value)) {
            return Err(ConfigurationError("invalid WebSocket subprotocols".into()));
        }
        self.protocols = protocols;
        Ok(self)
    }
    fn origin(&self, ctx: &Context<'_>) -> Result<(), RequestError> {
        let Some(value) = single(ctx, "origin")? else {
            return Ok(());
        };
        let origin = Origin::parse(value)?;
        let expected = if let Some(external) = ctx.external_request() {
            external
                .authority
                .map(|authority| format!("{}://{}", external.scheme, authority))
        } else {
            ctx.header("host").map(|host| {
                format!(
                    "{}://{}",
                    if ctx.extension::<TransportSecurity>() == Some(TransportSecurity::Tls) {
                        "https"
                    } else {
                        "http"
                    },
                    host
                )
            })
        };
        let valid = if self.origins.is_empty() {
            expected
                .and_then(|value| Origin::parse(&value).ok())
                .is_some_and(|expected| expected == origin)
        } else {
            self.origins.contains(&origin)
        };
        if !valid {
            return Err(crate::security::request_error(
                "websocket_origin_denied",
                StatusCode::FORBIDDEN,
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Origin {
    scheme: String,
    host: String,
    port: u16,
}
impl Origin {
    fn parse(value: &str) -> Result<Self, RequestError> {
        let uri: http::Uri = value.parse().map_err(|_| invalid())?;
        let scheme = uri
            .scheme_str()
            .filter(|scheme| *scheme == "http" || *scheme == "https")
            .ok_or_else(invalid)?;
        let authority = uri.authority().ok_or_else(invalid)?;
        crate::Https::redirect(authority.as_str()).map_err(|_| invalid())?;
        if uri
            .path_and_query()
            .is_some_and(|path| path.as_str() != "/" && !path.as_str().is_empty())
        {
            return Err(invalid());
        }
        Ok(Self {
            scheme: scheme.into(),
            host: authority.host().to_ascii_lowercase(),
            port: authority
                .port_u16()
                .unwrap_or(if scheme == "https" { 443 } else { 80 }),
        })
    }
}
fn invalid() -> RequestError {
    crate::security::request_error("invalid_websocket_handshake", StatusCode::BAD_REQUEST)
}
fn single<'a>(ctx: &'a Context<'_>, name: &str) -> Result<Option<&'a str>, RequestError> {
    let mut values = ctx.headers().get_all(name).iter();
    let first = values.next();
    if values.next().is_some() {
        return Err(invalid());
    }
    first
        .map(|value| value.to_str().map_err(|_| invalid()))
        .transpose()
}
fn token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}
impl Context<'_> {
    pub fn websocket<F, Fut>(
        &self,
        options: WebSocketOptions,
        callback: F,
    ) -> Result<Response, RequestError>
    where
        F: FnOnce(WebSocket, CancellationToken) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        if self.version() != http::Version::HTTP_11 {
            return Err(invalid());
        }
        for name in [
            "connection",
            "upgrade",
            "sec-websocket-key",
            "sec-websocket-version",
        ] {
            single(self, name)?;
        }
        options.origin(self)?;
        let request = self.request();
        let mut response =
            create_response_with_body(&request, || crate::Body::new(hyper::body::Bytes::new()))
                .map_err(|_| invalid())?;
        if let Some(offered) = single(self, "sec-websocket-protocol")? {
            let offered: Vec<_> = offered.split(',').map(str::trim).collect();
            if offered.len() > 32 || offered.iter().any(|value| !token(value)) {
                return Err(invalid());
            }
            if let Some(protocol) = options
                .protocols
                .iter()
                .find(|protocol| offered.contains(&protocol.as_str()))
            {
                response.headers_mut().insert(
                    "sec-websocket-protocol",
                    protocol.parse().map_err(|_| invalid())?,
                );
            }
        }
        let config = WebSocketConfig::default()
            .max_message_size(Some(options.message_size))
            .max_frame_size(Some(options.frame_size))
            .write_buffer_size(16384.min(options.frame_size))
            .max_write_buffer_size(options.message_size + 65536);
        self.upgrade(response, move |upgraded, stop| async move {
            let socket = WebSocketStream::from_raw_socket(
                TokioIo::new(upgraded),
                Role::Server,
                Some(config),
            )
            .await;
            callback(socket, stop).await;
        })
    }
}
