use crate::{
    Authentication, Context, CookieSettings, Cryptography, IntoResponse, Principal, RequestError,
    Response, SecurityError, StatusCode,
};
use serde::{Deserialize, Serialize};
use std::{future::Future, pin::Pin, sync::Arc};
type LookupFuture = Pin<Box<dyn Future<Output = Result<Option<Principal>, SecurityError>> + Send>>;
type Lookup = Arc<dyn Fn(String, Context<'static>) -> LookupFuture + Send + Sync>;
#[derive(Clone)]
pub struct FormsAuthentication {
    pub cookie: CookieSettings,
    pub lifetime: u64,
    pub redirect: bool,
    login: String,
    crypto: Cryptography,
    lookup: Lookup,
}
#[derive(Serialize, Deserialize)]
struct Ticket {
    user: String,
    issued: u64,
    expires: u64,
}
impl FormsAuthentication {
    pub fn new<F, Fut>(crypto: Cryptography, login: &str, lookup: F) -> Result<Self, SecurityError>
    where
        F: Fn(String, Context<'static>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<Principal>, SecurityError>> + Send + 'static,
    {
        validate_target(login)?;
        Ok(Self {
            cookie: CookieSettings::new("_nrx_auth"),
            lifetime: 3600,
            redirect: true,
            login: login.into(),
            crypto,
            lookup: Arc::new(move |user, ctx| Box::pin(lookup(user, ctx))),
        })
    }
    pub fn authentication(self) -> Result<Authentication, SecurityError> {
        self.cookie.validate()?;
        if self.lifetime == 0 || self.lifetime > 31536000 {
            return Err(SecurityError("invalid authentication lifetime"));
        }
        let config = self.clone();
        let mut authentication = Authentication::stateless(move |ctx| {
            let config = config.clone();
            async move {
                let Some(cookie) = ctx.cookie(&config.cookie.name)? else {
                    return Ok(None);
                };
                let ticket = config
                    .crypto
                    .open(&config.purpose(), &cookie)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Ticket>(&bytes).ok())
                    .filter(|ticket| {
                        crate::security::valid_time(
                            ticket.issued,
                            ticket.expires,
                            crate::security::now(&ctx),
                        )
                    });
                let Some(ticket) = ticket else {
                    ctx.delete_cookie(&config.cookie)?;
                    return Ok(None);
                };
                Ok((config.lookup)(ticket.user, ctx)
                    .await?
                    .map(|user| user.with_scheme("Forms")))
            }
        });
        authentication.forms = Some(self);
        Ok(authentication)
    }
    fn purpose(&self) -> String {
        format!(
            "forms-v1:{}:{}:{}",
            self.cookie.name,
            self.cookie.path,
            self.cookie.domain.as_deref().unwrap_or("")
        )
    }
    pub(crate) fn challenge(&self, ctx: &Context<'_>, response: &mut Response) {
        if self.redirect && response.status() == StatusCode::UNAUTHORIZED && !ajax(ctx) {
            let login = crate::Url::new(&ctx.application_base)
                .map(|url| url.expand(&format!("~{}", self.login)));
            if let Ok(login) = login {
                let separator = if login.contains('?') { '&' } else { '?' };
                let original = ctx.original_uri();
                let target = original.path_and_query().map(|v| v.as_str()).unwrap_or("/");
                let location = format!(
                    "{login}{separator}returnUrl={}",
                    crate::encode_component(target)
                );
                if let Ok(location) = http::HeaderValue::from_str(&location) {
                    *response = StatusCode::FOUND.into_response();
                    response
                        .headers_mut()
                        .insert(http::header::LOCATION, location);
                }
            }
        }
    }
}
fn ajax(ctx: &Context<'_>) -> bool {
    ctx.header("x-requested-with")
        .is_some_and(|v| v.eq_ignore_ascii_case("XMLHttpRequest"))
}
fn validate_target(target: &str) -> Result<(), SecurityError> {
    if !target.starts_with('/')
        || target.starts_with("//")
        || target.len() > 4096
        || target.contains('#')
        || target.chars().any(|c| c.is_control() || c == '\\')
    {
        return Err(SecurityError("invalid return target"));
    }
    let mut decoded = target.to_owned();
    for _ in 0..4 {
        let next = percent_encoding::percent_decode_str(&decoded)
            .decode_utf8()
            .map_err(|_| SecurityError("invalid return target"))?
            .into_owned();
        if next.starts_with("//")
            || next.chars().any(|c| c.is_control() || c == '\\')
            || next
                .split('?')
                .next()
                .unwrap_or("")
                .split('/')
                .any(|part| part == ".." || part == ".")
        {
            return Err(SecurityError("invalid return target"));
        }
        if next == decoded {
            return Ok(());
        }
        decoded = next;
    }
    Err(SecurityError("invalid return target"))
}
impl Context<'_> {
    /// Call only after application credential validation. CSRF validation is mandatory.
    pub async fn login(
        &self,
        user: &str,
        remember: Option<u64>,
        target: Option<&str>,
    ) -> Result<Response, RequestError> {
        self.auth_mutation().await?;
        let config = self
            .extension::<FormsAuthentication>()
            .ok_or_else(unavailable)?;
        if user.is_empty() || user.len() > 512 || user.chars().any(char::is_control) {
            return Err(unavailable());
        }
        let target = self.return_target(target)?;
        let seconds = remember.unwrap_or(config.lifetime);
        if seconds == 0 || seconds > 31536000 {
            return Err(unavailable());
        }
        let ticket = Ticket {
            user: user.into(),
            issued: crate::security::now(self),
            expires: crate::security::expiry(self, seconds)?,
        };
        let token = config
            .crypto
            .seal(
                &config.purpose(),
                &serde_json::to_vec(&ticket).map_err(|_| unavailable())?,
            )
            .map_err(|_| unavailable())?;
        self.set_cookie(&config.cookie, &token, remember)
            .map_err(|_| unavailable())?;
        Ok(auth_response(self, target))
    }
    pub async fn logout(&self, target: Option<&str>) -> Result<Response, RequestError> {
        self.auth_mutation().await?;
        let target = self.return_target(target)?;
        let config = self
            .extension::<FormsAuthentication>()
            .ok_or_else(unavailable)?;
        self.delete_cookie(&config.cookie)
            .map_err(|_| unavailable())?;
        Ok(auth_response(self, target))
    }
    async fn auth_mutation(&self) -> Result<(), RequestError> {
        if [http::Method::GET, http::Method::HEAD, http::Method::OPTIONS].contains(self.method()) {
            return Err(crate::security::request_error(
                "unsafe_authentication_method",
                StatusCode::METHOD_NOT_ALLOWED,
            ));
        }
        self.validate_csrf().await
    }
    fn return_target(&self, target: Option<&str>) -> Result<Option<String>, RequestError> {
        let Some(target) = target else {
            return Ok(None);
        };
        validate_target(target).map_err(|_| {
            crate::security::request_error("invalid_return_target", StatusCode::BAD_REQUEST)
        })?;
        let path = target.split('?').next().unwrap_or("");
        if !self.application_base.is_empty()
            && path != self.application_base
            && !path.starts_with(&format!("{}/", self.application_base.trim_end_matches('/')))
        {
            return Err(crate::security::request_error(
                "invalid_return_target",
                StatusCode::BAD_REQUEST,
            ));
        }
        Ok(Some(target.into()))
    }
}
fn unavailable() -> RequestError {
    crate::security::request_error(
        "forms_authentication_unavailable",
        StatusCode::INTERNAL_SERVER_ERROR,
    )
}
fn auth_response(ctx: &Context<'_>, target: Option<String>) -> Response {
    let mut response = StatusCode::OK.into_response();
    if !ajax(ctx)
        && let Some(target) = target
        && let Ok(value) = http::HeaderValue::from_str(&target)
    {
        *response.status_mut() = StatusCode::FOUND;
        response.headers_mut().insert(http::header::LOCATION, value);
    }
    response
}
