use crate::{
    ComponentConfiguration, Context, CookieSettings, Cryptography, Nancy, RequestError,
    SecurityError, StatusCode,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use subtle::ConstantTimeEq;

type Validator = Arc<dyn Fn(&Context<'_>) -> Result<(), SecurityError> + Send + Sync>;
#[derive(Clone)]
pub struct Csrf {
    pub cookie: CookieSettings,
    pub lifetime: u64,
    pub field: String,
    pub header: String,
    pub safe_methods: Vec<http::Method>,
    crypto: Cryptography,
    validator: Option<Validator>,
}
impl ComponentConfiguration for Csrf {}
impl Csrf {
    pub fn new(crypto: Cryptography) -> Self {
        Self {
            cookie: CookieSettings::new("_nrx_csrf"),
            lifetime: 3600,
            field: "csrf_token".into(),
            header: "x-csrf-token".into(),
            safe_methods: vec![http::Method::GET, http::Method::HEAD, http::Method::OPTIONS],
            crypto,
            validator: None,
        }
    }
    pub fn validator(
        mut self,
        validator: impl Fn(&Context<'_>) -> Result<(), SecurityError> + Send + Sync + 'static,
    ) -> Self {
        self.validator = Some(Arc::new(validator));
        self
    }
    fn validate(&self) -> Result<(), SecurityError> {
        self.cookie.validate()?;
        if self.lifetime == 0
            || self.lifetime > 86400
            || self.field.is_empty()
            || self.field.len() > 64
            || !self
                .field
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            || self.header.parse::<http::header::HeaderName>().is_err()
        {
            return Err(SecurityError("invalid CSRF configuration"));
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
struct Client {
    nonce: [u8; 32],
    issued: u64,
    expires: u64,
}
#[derive(Serialize, Deserialize)]
struct Token {
    client: [u8; 32],
    nonce: [u8; 32],
    issued: u64,
    expires: u64,
    subject: Option<String>,
    scheme: Option<String>,
}
fn denied() -> RequestError {
    crate::security::request_error("csrf_validation_failed", StatusCode::FORBIDDEN)
}
fn failed() -> RequestError {
    crate::security::request_error("csrf_unavailable", StatusCode::INTERNAL_SERVER_ERROR)
}
fn config<'a>(ctx: &'a Context<'_>) -> Result<&'a Csrf, RequestError> {
    ctx.environment().get::<Csrf>().ok_or_else(failed)
}
fn read_client(ctx: &Context<'_>, config: &Csrf) -> Option<Client> {
    let cookie = ctx.cookie(&config.cookie.name).ok()??;
    let client: Client =
        serde_json::from_slice(&config.crypto.open("csrf-client-v1", &cookie).ok()?).ok()?;
    crate::security::valid_time(client.issued, client.expires, crate::security::now(ctx))
        .then_some(client)
}
impl Context<'_> {
    pub fn csrf_token(&self) -> Result<String, RequestError> {
        crate::security::mark_private(self);
        let config = config(self)?;
        let client = match self
            .extension::<Client>()
            .or_else(|| read_client(self, config))
        {
            Some(client) => client,
            None => {
                let client = Client {
                    nonce: crate::cryptography::random().map_err(|_| failed())?,
                    issued: crate::security::now(self),
                    expires: crate::security::expiry(self, config.lifetime)?,
                };
                let bytes = serde_json::to_vec(&client).map_err(|_| failed())?;
                let cookie = config
                    .crypto
                    .seal("csrf-client-v1", &bytes)
                    .map_err(|_| failed())?;
                self.set_cookie(&config.cookie, &cookie, None)
                    .map_err(|_| failed())?;
                client
            }
        };
        self.insert(client.clone());
        let user = self.user();
        let token = Token {
            client: client.nonce,
            nonce: crate::cryptography::random().map_err(|_| failed())?,
            issued: crate::security::now(self),
            expires: client.expires,
            subject: user.subject().map(str::to_owned),
            scheme: user
                .identity()
                .and_then(|id| id.scheme())
                .map(str::to_owned),
        };
        config
            .crypto
            .seal(
                "csrf-token-v1",
                &serde_json::to_vec(&token).map_err(|_| failed())?,
            )
            .map_err(|_| failed())
    }
    pub fn anti_forgery(&self) -> Result<String, RequestError> {
        let token = self.csrf_token()?;
        Ok(format!(
            "<input type=\"hidden\" name=\"{}\" value=\"{}\">",
            config(self)?.field,
            token
        ))
    }
    pub async fn validate_csrf(&self) -> Result<(), RequestError> {
        crate::security::mark_private(self);
        let config = config(self)?;
        let client = read_client(self, config).ok_or_else(denied)?;
        let supplied = supplied(self, config).await?;
        let bytes = config
            .crypto
            .open("csrf-token-v1", &supplied)
            .map_err(|_| denied())?;
        let token: Token = serde_json::from_slice(&bytes).map_err(|_| denied())?;
        let user = self.user();
        if !bool::from(token.client.ct_eq(&client.nonce))
            || !crate::security::valid_time(token.issued, token.expires, crate::security::now(self))
            || token.expires > client.expires
            || token.subject.as_deref() != user.subject()
            || token.scheme.as_deref() != user.identity().and_then(|id| id.scheme())
        {
            return Err(denied());
        }
        if let Some(validator) = &config.validator {
            crate::pipeline::protected(crate::ErrorStage::Before, || {
                validator(self).map_err(|_| denied())
            })?;
        }
        Ok(())
    }
}
async fn supplied(ctx: &Context<'_>, config: &Csrf) -> Result<String, RequestError> {
    let headers: Vec<_> = ctx
        .headers()
        .get_all(config.header.as_str())
        .iter()
        .collect();
    if headers.len() > 1 {
        return Err(denied());
    }
    let header = headers
        .first()
        .map(|v| v.to_str().map(str::to_owned).map_err(|_| denied()))
        .transpose()?;
    let content = ctx
        .header("content-type")
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("");
    let values = if content.eq_ignore_ascii_case("application/x-www-form-urlencoded") {
        crate::binding::form(ctx)
            .map_err(|_| denied())?
            .values(&config.field)
            .iter()
            .map(|value| match value {
                crate::ParameterValue::Text(value) => value.clone(),
                crate::ParameterValue::Null => String::new(),
            })
            .collect::<Vec<_>>()
    } else if crate::multipart::supports(ctx) {
        ctx.multipart()
            .await
            .map_err(|_| denied())?
            .fields
            .values(&config.field)
            .iter()
            .map(|value| match value {
                crate::ParameterValue::Text(value) => value.clone(),
                crate::ParameterValue::Null => String::new(),
            })
            .collect()
    } else {
        vec![]
    };
    if values.len() > 1 {
        return Err(denied());
    }
    match (header, values.into_iter().next()) {
        (Some(header), Some(form)) if header != form => Err(denied()),
        (Some(value), _) | (_, Some(value)) if !value.is_empty() => Ok(value),
        _ => Err(denied()),
    }
}
pub(crate) async fn guard(ctx: &Context<'_>) -> Result<(), RequestError> {
    if !config(ctx)?.safe_methods.contains(ctx.method()) {
        ctx.validate_csrf().await?;
    }
    Ok(())
}
impl Nancy {
    pub fn csrf(mut self, config: Csrf) -> Result<Self, SecurityError> {
        config.validate()?;
        self.environment = Arc::new(self.environment.updated(config));
        crate::routing::cache_mut(&mut self.routes);
        Ok(self)
    }
    pub fn validate_csrf(self) -> Self {
        self.update_security(|scope| scope.csrf = true)
    }
}
