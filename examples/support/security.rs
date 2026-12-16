use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use nancyrx::{
    Authentication, Authorization, ClaimRequirement, Context, Cryptography, Csrf, Nancy, Principal,
    SecurityError, Sessions, Views,
};
use serde_json::json;

/// Load a persisted development key without changing process-global environment state.
pub fn configured_application(encoded: &str) -> Result<Nancy, SecurityError> {
    let bytes = zeroize::Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| SecurityError("invalid example protection key encoding"))?,
    );
    let material =
        nancyrx::KeyMaterial::new("development", nancyrx::KeyBytes::from_slice(&bytes)?)?;
    let ring = nancyrx::KeyRing::new("development", [material])?;
    application(Cryptography::new(ring)?)
}

pub fn application(crypto: Cryptography) -> Result<Nancy, SecurityError> {
    // Demonstration only: production applications supply a real token verifier.
    let authentication = Authentication::stateless(|ctx| async move {
        Ok(ctx
            .header("authorization")
            .filter(|value| *value == "Bearer example")
            .map(|_| Principal::authenticated("alice").claim("role", "reader")))
    });
    let views=Views::new().template("Preferences.html","<form method=\"post\" action=\"{{ url('~/api/preferences') }}\">{{ anti_forgery() }}<button>Save preference</button></form>")
        .map_err(|_|SecurityError("invalid example view"))?;
    Ok(Nancy::new("/")
        .cryptography(crypto.clone())
        .sessions(Sessions::cookie(crypto.clone()))?
        .csrf(Csrf::new(crypto))?
        .views(views)
        .get("/", || "Hello, NancyRx!\n")
        .include(
            Nancy::new("/api")
                .authentication(authentication)
                .authorize(Authorization::all_claims([ClaimRequirement::is(
                    "role", "reader",
                )]))
                .validate_csrf()
                .get("/", |ctx: &Context| {
                    format!("Hello, {}!", ctx.user().subject().unwrap_or("anonymous"))
                })
                .get("/token", |ctx: &Context| ctx.csrf_token())
                .get("/form", |ctx: &Context| {
                    ctx.view("Preferences.html", json!({}))
                })
                .post("/preferences", |ctx: &Context| {
                    ctx.session().insert("theme", "dark")
                })
                .get("/preferences", |ctx: &Context| {
                    ctx.session()
                        .get::<String>("theme")
                        .map(|theme| theme.unwrap_or_else(|| "default".into()))
                }),
        ))
}
