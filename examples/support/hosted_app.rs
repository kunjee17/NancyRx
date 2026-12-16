use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use nancyrx::{
    Authentication, ConfigurationError, Context, Cryptography, Csrf, Favicon, Host, HostReport,
    Https, Json, KeyBytes, KeyMaterial, KeyRing, Nancy, Principal, RouteConfiguration, Sessions,
    StaticContent, TrustedProxies, Views,
};
use std::{future::Future, sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;
pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub struct Deployment {
    pub bind: String,
    base: String,
    allow_http: bool,
    key: Zeroizing<String>,
    token: Arc<Zeroizing<String>>,
    proxies: Option<TrustedProxies>,
    pub host: Host,
}
impl Deployment {
    pub fn from_env() -> Result<Self, ConfigurationError> {
        Self::from_values(|name| std::env::var(name).ok())
    }
    pub fn from_values(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigurationError> {
        let key = Zeroizing::new(
            get("NANCY_SECURITY_KEY")
                .filter(|key| !key.is_empty())
                .ok_or_else(|| ConfigurationError("missing NANCY_SECURITY_KEY".into()))?,
        );
        let token = get("NANCY_BEARER_TOKEN")
            .filter(|token| (32..=1024).contains(&token.len()))
            .ok_or_else(|| {
                ConfigurationError("NANCY_BEARER_TOKEN must contain 32..=1024 bytes".into())
            })?;
        if token.chars().any(char::is_control) {
            return Err(ConfigurationError("invalid NANCY_BEARER_TOKEN".into()));
        }
        let bind = get("NANCY_BIND").unwrap_or_else(|| "0.0.0.0:3000".into());
        bind.parse::<std::net::SocketAddr>()
            .map_err(|_| ConfigurationError("invalid NANCY_BIND socket address".into()))?;
        let base = get("NANCY_BASE")
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_owned();
        nancyrx::Url::new(&base).map_err(|_| ConfigurationError("invalid NANCY_BASE".into()))?;
        if base.len() > 128 {
            return Err(ConfigurationError("NANCY_BASE exceeds 128 bytes".into()));
        }
        let allow_http = match get("NANCY_ALLOW_HTTP").as_deref() {
            None | Some("0") => false,
            Some("1") => true,
            _ => return Err(ConfigurationError("NANCY_ALLOW_HTTP must be 0 or 1".into())),
        };
        let proxies = get("NANCY_TRUSTED_PROXIES")
            .map(|value| TrustedProxies::new(value.split(',').map(str::trim)))
            .transpose()?;
        let limit = number(&get, "NANCY_CONNECTION_LIMIT", 1024)?;
        let drain = number(&get, "NANCY_DRAIN_SECONDS", 30)?;
        let host = Host::new()
            .max_connections(limit)?
            .drain_timeout(Duration::from_secs(
                drain
                    .try_into()
                    .map_err(|_| ConfigurationError("invalid drain interval".into()))?,
            ))?
            .on_error(|error| eprintln!("host event: {error:?}"));
        Ok(Self {
            bind,
            base,
            allow_http,
            key,
            token: Arc::new(Zeroizing::new(token)),
            proxies,
            host,
        })
    }
    pub fn application(&self) -> Result<Nancy, Error> {
        let bytes = Zeroizing::new(
            URL_SAFE_NO_PAD
                .decode(self.key.as_bytes())
                .map_err(|_| ConfigurationError("invalid NANCY_SECURITY_KEY encoding".into()))?,
        );
        let crypto = Cryptography::new(KeyRing::new(
            "primary",
            [KeyMaterial::new("primary", KeyBytes::from_slice(&bytes)?)?],
        )?)?;
        let mut sessions = Sessions::cookie(crypto.clone());
        let mut csrf = Csrf::new(crypto);
        let path = if self.base.is_empty() {
            "/"
        } else {
            &self.base
        };
        for cookie in [&mut sessions.cookie, &mut csrf.cookie] {
            cookie.path = path.into();
            cookie.secure = !self.allow_http;
        }
        let assets = StaticContent::empty().favicon(Favicon::Disabled).embedded(
            "/assets",
            [(
                "app.css".into(),
                hyper::body::Bytes::from_static(b"body { font-family: sans-serif; }"),
            )],
        )?;
        let views=Views::new().template("Home.html","<!doctype html><link rel=\"stylesheet\" href=\"{{ url('~/assets/app.css') }}\"><h1>Hello, NancyRx!</h1>")?
            .template("Form.html","<form method=\"post\" action=\"{{ url('~/api/preferences') }}\">{{ anti_forgery() }}<button>Save</button></form>")?;
        let token = self.token.clone();
        let authentication = Authentication::stateless(move |ctx| {
            let token = token.clone();
            async move {
                Ok(ctx
                    .header("authorization")
                    .and_then(|value| value.strip_prefix("Bearer "))
                    .filter(|value| bool::from(value.as_bytes().ct_eq(token.as_bytes())))
                    .map(|_| Principal::authenticated("service-client")))
            }
        });
        let mut api=Nancy::new("/api").authentication(authentication).requires_authentication().validate_csrf()
            .get("/",|ctx:&Context|Json(serde_json::json!({"user":ctx.user().subject(),"url":ctx.external_url("~/api").unwrap_or_else(|_|ctx.expand_path("~/api"))})))
            .get("/form",|ctx:&Context|ctx.view("Form.html",serde_json::json!({})))
            .post("/preferences",|ctx:&Context|ctx.session().insert("theme","dark"))
            .get("/preferences",|ctx:&Context|ctx.session().get::<String>("theme").map(|value|value.unwrap_or_else(||"default".into())));
        if !self.allow_http {
            api = api.require_https(Https::reject());
        }
        #[cfg(feature = "websockets")]
        {
            api=api.get("/ws",|ctx:&Context|ctx.websocket(nancyrx::WebSocketOptions::default(),|mut socket,stop|async move{
            use futures_util::{StreamExt,SinkExt};
            loop {tokio::select!{_ = stop.cancelled()=>{let _=socket.close(None).await;break;},message=socket.next()=>match message{Some(Ok(message))if message.is_text()||message.is_binary()=>{if socket.send(message).await.is_err(){break;}},Some(Ok(message))if message.is_close()=>break,Some(Ok(_))=>{},_=>break}}}
        }));
        }
        let mut app = Nancy::new("/")
            .routing_config(RouteConfiguration {
                application_base: self.base.clone(),
                ..Default::default()
            })
            .sessions(sessions)?
            .csrf(csrf)?
            .static_content(assets)?
            .views(views)
            .get("/", |ctx: &Context| {
                ctx.view("Home.html", serde_json::json!({}))
            })
            .get("/health", || "ok")
            .include(api);
        if let Some(proxies) = &self.proxies {
            app = app.trusted_proxies(proxies.clone());
        }
        Ok(app)
    }
}
fn number(
    get: &impl Fn(&str) -> Option<String>,
    name: &str,
    default: usize,
) -> Result<usize, ConfigurationError> {
    get(name)
        .map(|value| {
            value
                .parse::<usize>()
                .ok()
                .filter(|value| *value > 0)
                .ok_or_else(|| ConfigurationError(format!("invalid {name}")))
        })
        .unwrap_or(Ok(default))
}
pub async fn serve(
    configuration: Deployment,
    shutdown: impl Future<Output = ()> + Send,
) -> Result<HostReport, Error> {
    let app = configuration.application()?;
    let listener = tokio::net::TcpListener::bind(&configuration.bind).await?;
    println!("LISTENING {}", listener.local_addr()?);
    Ok(configuration
        .host
        .serve_until(listener, app, shutdown)
        .await?)
}
