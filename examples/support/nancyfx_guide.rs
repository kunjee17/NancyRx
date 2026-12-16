// A concept guide: explicit modules, injected identities and native template rendering.
use nancyrx::{
    Authentication, Authorization, Context, Cryptography, Csrf, FormsAuthentication, Https,
    Identity, Json, Nancy, Principal, SecurityError, Sessions, StatusCode, ValidationError,
    ValidationResult, Validators, Views, negotiate,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
pub type Error = Box<dyn std::error::Error + Send + Sync>;
#[derive(Deserialize)]
pub struct Message {
    pub title: String,
}
#[derive(Deserialize)]
struct Login {
    user: String,
    password: String,
    #[serde(default, rename = "csrf_token")]
    _csrf: Option<String>,
}

/// This small example injects synchronous verifiers. Production applications may
/// instead compose async identity stores using Authentication::stateless and the
/// FormsAuthentication lookup callback; see docs/security.md.
pub fn application<U, T>(
    crypto: Cryptography,
    allow_http: bool,
    verify_user: U,
    verify_token: T,
) -> Result<Nancy, Error>
where
    U: Fn(&str, &str) -> bool + Send + Sync + 'static,
    T: Fn(&str) -> bool + Send + Sync + 'static,
{
    let mut forms = FormsAuthentication::new(crypto.clone(), "/ui/login", |user, _| async move {
        // Tickets are issued only after the injected verifier succeeds. Replace
        // this with an account-status lookup when users can be revoked/deleted.
        Ok(Some(Principal::authenticated(user)))
    })?;
    forms.cookie.path = "/ui".into();
    forms.cookie.secure = !allow_http;
    let auth = forms.authentication()?;
    let mut sessions = Sessions::cookie(crypto.clone());
    sessions.cookie.path = "/ui".into();
    sessions.cookie.secure = !allow_http;
    let mut csrf = Csrf::new(crypto);
    csrf.cookie.path = "/ui".into();
    csrf.cookie.secure = !allow_http;
    let views=Views::new()
        .template("GuideLogin.html",r#"<!doctype html><h1>Sign in</h1><form method="post" action="{{ url('~/ui/login') }}">{{ anti_forgery() }}<label>User <input name="user" autocomplete="username"></label><label>Password <input type="password" name="password" autocomplete="current-password"></label><button>Sign in</button></form>"#)?
        .template("GuideHome.html",r#"<!doctype html><h1>Hello, {{ user }}!</h1><form method="post" action="{{ url('~/ui/preferences') }}">{{ anti_forgery() }}<button>Save preference</button></form><form method="post" action="{{ url('~/ui/logout') }}">{{ anti_forgery() }}<button>Sign out</button></form>"#)?;
    let verify_user = Arc::new(verify_user);
    let login = Nancy::new("/ui")
        .authentication(auth.clone())
        .validate_csrf()
        .get("/login", |ctx: &Context| {
            ctx.view("GuideLogin.html", json!({}))
        })
        .get("/token", |ctx: &Context| ctx.csrf_token())
        .post_async("/login", move |ctx: Context<'static>| {
            let verify = verify_user.clone();
            async move {
                let input = ctx.bind_form::<Login>().map_err(|error| {
                    let mut failure =
                        nancyrx::RequestError::new(nancyrx::ErrorStage::Binding, "invalid_login");
                    failure.status = error.status;
                    failure
                })?;
                if !verify(&input.user, &input.password) {
                    return Ok::<_, nancyrx::RequestError>(
                        StatusCode::UNAUTHORIZED.into_response(),
                    );
                }
                ctx.login(&input.user, None, Some("/ui")).await
            }
        });
    let ui = Nancy::new("/ui")
        .authentication(auth)
        .authorize(Authorization::predicate(|principal| {
            principal
                .identity()
                .is_some_and(|identity| identity.scheme() == Some("Forms"))
        }))
        .validate_csrf()
        .get("/", |ctx: &Context| {
            ctx.view("GuideHome.html", json!({"user":ctx.user().subject()}))
        })
        .get("/preferences", |ctx: &Context| {
            ctx.session()
                .get::<String>("theme")
                .map(|value| value.unwrap_or_else(|| "default".into()))
        })
        .post("/preferences", |ctx: &Context| {
            ctx.session().insert("theme", "dark")
        })
        .post_async("/logout", |ctx: Context<'static>| async move {
            ctx.logout(Some("/ui/login")).await
        });
    let verify_token = Arc::new(verify_token);
    let bearer = Authentication::stateless(move |ctx| {
        let verify = verify_token.clone();
        async move {
            Ok(ctx
                .header("authorization")
                .and_then(|header| header.strip_prefix("Bearer "))
                .filter(|token| verify(token))
                .map(|_| Principal::new([Identity::authenticated("Bearer", "api-client")])))
        }
    });
    let api = Nancy::new("/api")
        .authentication(bearer)
        .authorize(Authorization::predicate(|principal| {
            principal
                .identity()
                .is_some_and(|identity| identity.scheme() == Some("Bearer"))
        }))
        .get("/greet/{name}", |ctx: &Context| {
            negotiate(json!({"hello":ctx.params["name"]}))
        })
        .post("/messages", |ctx: &Context| {
            ctx.bind_validate::<Message>()
                .map(|message| Json(json!({"title":message.title})))
        });
    let validators = Validators::new().check("guide.message", |message: &Message, _| {
        if message.title.trim().is_empty() || message.title.len() > 128 {
            ValidationResult::new([ValidationError::new(
                "title",
                "length",
                "A title of 1..=128 bytes is required",
            )])
        } else {
            ValidationResult::default()
        }
    })?;
    let mut app = Nancy::new("/")
        .views(views)
        .sessions(sessions)?
        .csrf(csrf)?
        .validators(validators)
        .get("/", || "Hello, NancyRx!")
        .include(login)
        .include(ui)
        .include(api);
    if !allow_http {
        app = app.global_https(Https::reject());
    }
    Ok(app)
}

pub fn from_env() -> Result<Nancy, Error> {
    from_values(|name| std::env::var(name).ok())
}

pub fn from_values(get: impl Fn(&str) -> Option<String>) -> Result<Nancy, Error> {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use subtle::ConstantTimeEq;
    use zeroize::Zeroizing;
    let key = Zeroizing::new(
        get("NANCY_SECURITY_KEY").ok_or(SecurityError("missing NANCY_SECURITY_KEY"))?,
    );
    let key = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(key.as_bytes())
            .map_err(|_| SecurityError("invalid NANCY_SECURITY_KEY"))?,
    );
    let crypto = Cryptography::new(nancyrx::KeyRing::new(
        "primary",
        [nancyrx::KeyMaterial::new(
            "primary",
            nancyrx::KeyBytes::from_slice(&key)?,
        )?],
    )?)?;
    let password = Zeroizing::new(
        get("NANCY_EXAMPLE_PASSWORD").ok_or(SecurityError("missing NANCY_EXAMPLE_PASSWORD"))?,
    );
    let token = Zeroizing::new(
        get("NANCY_BEARER_TOKEN").ok_or(SecurityError("missing NANCY_BEARER_TOKEN"))?,
    );
    if !(12..=1024).contains(&password.len()) || !(32..=1024).contains(&token.len()) {
        return Err(SecurityError("invalid example credential length").into());
    }
    let allow_http = match get("NANCY_ALLOW_HTTP").as_deref() {
        None | Some("0") => false,
        Some("1") => true,
        _ => return Err(SecurityError("NANCY_ALLOW_HTTP must be 0 or 1").into()),
    };
    application(
        crypto,
        allow_http,
        move |user, candidate| {
            user == "alice" && bool::from(candidate.as_bytes().ct_eq(password.as_bytes()))
        },
        move |candidate| bool::from(candidate.as_bytes().ct_eq(token.as_bytes())),
    )
}
use nancyrx::IntoResponse;
