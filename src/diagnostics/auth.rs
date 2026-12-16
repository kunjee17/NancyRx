use super::{Diagnostics, commands::failure};
use crate::{
    Authentication, Context, CookieSettings, Cryptography, Principal, RequestError, SameSite,
    SecurityError, StatusCode,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    num::NonZeroU32,
    sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

const ITERATIONS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
pub(super) struct Password {
    salt: [u8; 16],
    derived: Zeroizing<[u8; 32]>,
}
impl Password {
    pub(super) fn new(secret: &str) -> Result<Self, SecurityError> {
        if !(12..=1024).contains(&secret.len()) {
            return Err(SecurityError(
                "diagnostics password must contain 12..=1024 bytes",
            ));
        }
        let mut salt = [0; 16];
        SystemRandom::new()
            .fill(&mut salt)
            .map_err(|_| SecurityError("diagnostics randomness unavailable"))?;
        let mut derived = Zeroizing::new([0; 32]);
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            ITERATIONS,
            &salt,
            secret.as_bytes(),
            derived.as_mut(),
        );
        Ok(Self { salt, derived })
    }
    fn verify(&self, secret: &str) -> bool {
        pbkdf2::verify(
            pbkdf2::PBKDF2_HMAC_SHA256,
            ITERATIONS,
            &self.salt,
            secret.as_bytes(),
            self.derived.as_ref(),
        )
        .is_ok()
    }
}
#[derive(Serialize, Deserialize)]
struct Ticket {
    id: String,
    issued: u64,
    expires: u64,
}
#[derive(Clone)]
struct CurrentSession(String);
#[derive(Clone)]
pub(super) struct OperatorSessions {
    crypto: Cryptography,
    password: Arc<Password>,
    pub(super) cookie: CookieSettings,
    purpose: String,
    lifetime: u64,
    capacity: usize,
    sessions: Arc<Mutex<HashMap<String, u64>>>,
    login: Arc<Semaphore>,
}
impl OperatorSessions {
    pub(super) fn authenticated(ctx: &Context<'_>) -> bool {
        ctx.extension::<CurrentSession>().is_some()
    }
    pub(super) fn new(
        config: &Diagnostics,
        path: &str,
        password: Arc<Password>,
    ) -> Result<Self, SecurityError> {
        let mut cookie = CookieSettings::new(&config.configuration.cookie_name);
        cookie.path = path.into();
        cookie.secure = config.secure;
        cookie.same_site = SameSite::Strict;
        cookie.validate()?;
        Ok(Self {
            crypto: config.crypto.clone(),
            purpose: format!(
                "diagnostics-v1:{path}:{}",
                URL_SAFE_NO_PAD.encode(password.salt)
            ),
            password,
            cookie,
            lifetime: u64::from(config.configuration.sliding_timeout_minutes) * 60,
            capacity: config.max_sessions,
            sessions: Arc::default(),
            login: Arc::new(Semaphore::new(1)),
        })
    }
    pub(super) fn authentication(&self) -> Authentication {
        let config = self.clone();
        Authentication::stateless(move |ctx| {
            let config = config.clone();
            async move { config.resolve(&ctx) }
        })
    }
    fn resolve(&self, ctx: &Context<'_>) -> Result<Option<Principal>, SecurityError> {
        let Some(cookie) = ctx.cookie(&self.cookie.name)? else {
            return Ok(None);
        };
        let ticket = self
            .crypto
            .unprotect(&self.purpose, &cookie)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Ticket>(&bytes).ok());
        let now = crate::security::now(ctx);
        let Some(ticket) =
            ticket.filter(|ticket| crate::security::valid_time(ticket.issued, ticket.expires, now))
        else {
            ctx.delete_cookie(&self.cookie)?;
            return Ok(None);
        };
        let expires = crate::security::expiry(ctx, self.lifetime)
            .map_err(|_| SecurityError("diagnostics clock unavailable"))?;
        {
            let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions.retain(|_, expiry| *expiry > now);
            let Some(current) = sessions.get_mut(&ticket.id) else {
                ctx.delete_cookie(&self.cookie)?;
                return Ok(None);
            };
            *current = expires;
        }
        self.cookie(
            ctx,
            Ticket {
                id: ticket.id.clone(),
                issued: now,
                expires,
            },
        )
        .map_err(|_| SecurityError("diagnostics session unavailable"))?;
        ctx.insert(CurrentSession(ticket.id));
        Ok(Some(
            Principal::authenticated("diagnostics-operator").with_scheme("Diagnostics"),
        ))
    }
    fn cookie(&self, ctx: &Context<'_>, ticket: Ticket) -> Result<(), RequestError> {
        let bytes = serde_json::to_vec(&ticket).map_err(|_| {
            failure(
                "diagnostics_session_unavailable",
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        })?;
        let token = self.crypto.protect(&self.purpose, &bytes).map_err(|_| {
            failure(
                "diagnostics_session_unavailable",
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        })?;
        ctx.set_cookie(&self.cookie, &token, None).map_err(|_| {
            failure(
                "diagnostics_session_unavailable",
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        })
    }
    pub(super) async fn login(
        &self,
        ctx: &Context<'_>,
        secret: String,
    ) -> Result<(), RequestError> {
        if secret.len() > 1024 {
            return Err(failure(
                "invalid_diagnostics_login",
                StatusCode::UNAUTHORIZED,
            ));
        }
        let slot = self
            .login
            .clone()
            .try_acquire_owned()
            .map_err(|_| failure("diagnostics_login_busy", StatusCode::TOO_MANY_REQUESTS))?;
        let password = self.password.clone();
        let secret = Zeroizing::new(secret);
        let valid = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            password.verify(&secret)
        })
        .await
        .map_err(|_| {
            failure(
                "diagnostics_login_unavailable",
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        })?;
        if !valid {
            return Err(failure(
                "invalid_diagnostics_login",
                StatusCode::UNAUTHORIZED,
            ));
        }
        let mut random = [0; 16];
        SystemRandom::new().fill(&mut random).map_err(|_| {
            failure(
                "diagnostics_randomness_unavailable",
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        })?;
        let id = URL_SAFE_NO_PAD.encode(random);
        let now = crate::security::now(ctx);
        let expires = crate::security::expiry(ctx, self.lifetime)?;
        {
            let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            sessions.retain(|_, expiry| *expiry > now);
            if let Some(current) = ctx.extension::<CurrentSession>() {
                sessions.remove(&current.0);
            }
            if sessions.len() == self.capacity {
                return Err(failure(
                    "diagnostics_session_limit",
                    StatusCode::TOO_MANY_REQUESTS,
                ));
            }
            sessions.insert(id.clone(), expires);
        }
        self.cookie(
            ctx,
            Ticket {
                id,
                issued: now,
                expires,
            },
        )
    }
    pub(super) fn logout(&self, ctx: &Context<'_>) -> Result<(), RequestError> {
        if let Some(session) = ctx.extension::<CurrentSession>() {
            self.sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&session.0);
        }
        ctx.delete_cookie(&self.cookie).map_err(|_| {
            failure(
                "diagnostics_session_unavailable",
                StatusCode::INTERNAL_SERVER_ERROR,
            )
        })
    }
}
