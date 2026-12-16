use crate::{Context, IntoResponse, Principal, RequestError, Response, SecurityError, StatusCode};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{future::Future, pin::Pin, sync::Arc};

type AuthFuture = Pin<Box<dyn Future<Output = Result<Option<Principal>, SecurityError>> + Send>>;
type Resolver = Arc<dyn Fn(Context<'static>) -> AuthFuture + Send + Sync>;
/// An async application-owned identity resolver. No bearer token format is imposed.
#[derive(Clone)]
pub struct Authentication {
    pub(crate) resolver: Resolver,
    pub(crate) basic: Option<BasicAuthentication>,
    pub(crate) forms: Option<crate::FormsAuthentication>,
}
impl Authentication {
    pub fn stateless<F, Fut>(resolve: F) -> Self
    where
        F: Fn(Context<'static>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Option<Principal>, SecurityError>> + Send + 'static,
    {
        Self {
            resolver: Arc::new(move |ctx| Box::pin(resolve(ctx))),
            basic: None,
            forms: None,
        }
    }
    pub(crate) async fn resolve(&self, ctx: &Context<'_>) -> Result<(), RequestError> {
        if let Some(forms) = &self.forms {
            ctx.insert(forms.clone());
        }
        if ctx.user().is_authenticated() {
            return Ok(());
        }
        let result = crate::pipeline::guarded(crate::ErrorStage::Before, async {
            (self.resolver)(ctx.owned()).await
        })
        .await
        .map_err(|_| failure())?
        .map_err(|_| failure())?;
        if let Some(user) = result {
            ctx.set_user(user);
        }
        Ok(())
    }
    pub(crate) fn challenge(&self, ctx: &Context<'_>, response: &mut Response) {
        if let Some(forms) = &self.forms {
            forms.challenge(ctx, response);
            return;
        }
        if response.status() != StatusCode::UNAUTHORIZED {
            return;
        }
        if let Some(basic) = &self.basic {
            let ajax = ctx
                .header("x-requested-with")
                .is_some_and(|v| v.eq_ignore_ascii_case("XMLHttpRequest"));
            if basic.prompt == BasicPrompt::Always
                || (basic.prompt == BasicPrompt::NonAjax && !ajax)
            {
                response
                    .headers_mut()
                    .insert(http::header::WWW_AUTHENTICATE, basic.challenge.clone());
            }
        }
    }
}
fn failure() -> RequestError {
    crate::security::request_error(
        "authentication_unavailable",
        StatusCode::INTERNAL_SERVER_ERROR,
    )
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BasicPrompt {
    Always,
    Never,
    NonAjax,
}
type BasicValidator =
    Arc<dyn Fn(&str, &str) -> Result<Option<Principal>, SecurityError> + Send + Sync>;
#[derive(Clone)]
pub struct BasicAuthentication {
    challenge: http::HeaderValue,
    prompt: BasicPrompt,
    validator: BasicValidator,
}
impl BasicAuthentication {
    pub fn new(
        realm: &str,
        validator: impl Fn(&str, &str) -> Result<Option<Principal>, SecurityError>
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, SecurityError> {
        if realm.trim().is_empty() || realm.len() > 256 || realm.chars().any(char::is_control) {
            return Err(SecurityError("invalid Basic realm"));
        }
        let realm = realm.replace('\\', "\\\\").replace('"', "\\\"");
        let challenge =
            http::HeaderValue::from_str(&format!("Basic realm=\"{realm}\", charset=\"UTF-8\""))
                .map_err(|_| SecurityError("invalid Basic realm"))?;
        Ok(Self {
            challenge,
            prompt: BasicPrompt::NonAjax,
            validator: Arc::new(validator),
        })
    }
    pub fn prompt(mut self, prompt: BasicPrompt) -> Self {
        self.prompt = prompt;
        self
    }
    pub fn authentication(self) -> Authentication {
        let config = self.clone();
        let mut auth = Authentication::stateless(move |ctx| {
            let config = config.clone();
            async move {
                if ctx
                    .headers()
                    .get_all(http::header::AUTHORIZATION)
                    .iter()
                    .count()
                    > 1
                {
                    return Ok(None);
                }
                let Some(header) = ctx.header("authorization") else {
                    return Ok(None);
                };
                if header.len() > 8192 {
                    return Ok(None);
                }
                let Some((scheme, encoded)) = header.split_once(' ') else {
                    return Ok(None);
                };
                if !scheme.eq_ignore_ascii_case("Basic") {
                    return Ok(None);
                }
                let Ok(bytes) = STANDARD.decode(encoded) else {
                    return Ok(None);
                };
                let bytes = zeroize::Zeroizing::new(bytes);
                let Ok(credentials) = std::str::from_utf8(&bytes) else {
                    return Ok(None);
                };
                let Some((username, password)) = credentials.split_once(':') else {
                    return Ok(None);
                };
                if username.is_empty() || credentials.chars().any(char::is_control) {
                    return Ok(None);
                }
                Ok((config.validator)(username, password)?.map(|user| user.with_scheme("Basic")))
            }
        });
        auth.basic = Some(self);
        auth
    }
}
/// Set only by the trusted server adapter after transport verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportSecurity {
    Plain,
    Tls,
}
#[derive(Clone, Debug)]
pub struct Https {
    authority: http::uri::Authority,
    redirect: bool,
}
impl Https {
    /// A configured canonical authority prevents redirects based on attacker supplied Host headers.
    pub fn redirect(authority: &str) -> Result<Self, SecurityError> {
        Self::new(authority, true)
    }
    pub fn reject() -> Self {
        Self {
            authority: http::uri::Authority::from_static("localhost"),
            redirect: false,
        }
    }
    fn new(authority: &str, redirect: bool) -> Result<Self, SecurityError> {
        let authority: http::uri::Authority = authority
            .parse()
            .map_err(|_| SecurityError("invalid HTTPS authority"))?;
        if authority.as_str().contains('@')
            || authority.host().is_empty()
            || authority.as_str().ends_with(":")
            || (authority.as_str() != authority.host() && authority.port_u16().is_none())
            || authority.port_u16() == Some(0)
        {
            return Err(SecurityError("invalid HTTPS authority"));
        }
        Ok(Self {
            authority,
            redirect,
        })
    }
    pub(crate) fn enforce(&self, ctx: &Context<'_>) -> Option<Response> {
        if ctx.extension::<TransportSecurity>() == Some(TransportSecurity::Tls) {
            return None;
        }
        if !self.redirect || ctx.method() != http::Method::GET {
            return Some(StatusCode::FORBIDDEN.into_response());
        }
        let original = ctx.original_uri();
        let target = format!(
            "https://{}{}",
            self.authority,
            original.path_and_query().map(|v| v.as_str()).unwrap_or("/")
        );
        let mut response = StatusCode::FOUND.into_response();
        match http::HeaderValue::from_str(&target) {
            Ok(value) => {
                response.headers_mut().insert(http::header::LOCATION, value);
            }
            Err(_) => return Some(StatusCode::BAD_REQUEST.into_response()),
        }
        Some(response)
    }
}
