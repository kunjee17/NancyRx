use super::{
    Diagnostics,
    auth::{OperatorSessions, Password},
    commands::failure,
};
use crate::{
    ConfigurationError, Context, Csrf, Https, IntoResponse, Json, Nancy, Pipeline, RequestError,
    RequestTracing, Response, SameSite, StatusCode, TransportConfiguration, Views,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

const LAYOUT: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>NancyRx diagnostics</title></head><body><h1>NancyRx diagnostics</h1><nav><a href="{{ base }}/information">Information</a> <a href="{{ base }}/traces">Request tracing</a> <a href="{{ base }}/configuration">Configuration</a> <a href="{{ base }}/commands">Interactive diagnostics</a></nav>{% block body %}{% endblock %}</body></html>"#;
pub(super) fn views() -> Views {
    Views::new().template("__diagnostics/Layout.html",LAYOUT).unwrap()
        .template("__diagnostics/Login.html",r#"{% extends "__diagnostics/Layout.html" %}{% block body %}<h2>Operator login</h2><form method="post" action="{{ base }}/login">{{ anti_forgery() }}<label>Password <input type="password" name="password" autocomplete="current-password" required></label><button>Log in</button></form>{% endblock %}"#).unwrap()
        .template("__diagnostics/Home.html",r#"{% extends "__diagnostics/Layout.html" %}{% block body %}<p>Authenticated operator session.</p><form method="post" action="{{ base }}/logout">{{ anti_forgery() }}<button>Log out</button></form>{% endblock %}"#).unwrap()
        .template("__diagnostics/Information.html",r#"{% extends "__diagnostics/Layout.html" %}{% block body %}<h2>Information</h2><pre>{{ data }}</pre>{% endblock %}"#).unwrap()
        .template("__diagnostics/Traces.html",r#"{% extends "__diagnostics/Layout.html" %}{% block body %}<h2>Request tracing</h2>{% for trace in traces %}<article><h3>{{ trace.id }} {{ trace.method }} {{ trace.route or '<unmatched>' }}</h3><p>Status {{ trace.status }}; {{ trace.elapsed_micros }} microseconds; {{ trace.outcome }}</p>{% for event in trace.events %}<p>{{ event.phase }} {{ event.elapsed_micros }} {{ event.label or '' }}</p>{% endfor %}</article>{% endfor %}<form method="post" action="{{ base }}/traces/clear">{{ anti_forgery() }}<button>Clear traces</button></form>{% endblock %}"#).unwrap()
        .template("__diagnostics/Configuration.html",r#"{% extends "__diagnostics/Layout.html" %}{% block body %}<h2>Configuration</h2><p>Routing, authentication, cryptography, TLS and host limits are startup-only.</p><form method="post" action="{{ base }}/configuration">{{ anti_forgery() }}<label><input type="checkbox" name="tracing" value="true" {% if tracing %}checked{% endif %}>Enable request tracing</label><button>Apply</button></form>{% endblock %}"#).unwrap()
        .template("__diagnostics/Commands.html",r#"{% extends "__diagnostics/Layout.html" %}{% block body %}<h2>Interactive diagnostics</h2>{% for command in commands %}<section><h3>{{ command.name }}</h3><p>{{ command.description }}</p><p>Arguments: {{ command.argument_type }}</p>{% for argument in command.arguments %}<p>{{ argument.name }}: {{ argument.kind }} — {{ argument.description }}</p>{% endfor %}<form method="post" action="{{ base }}/commands/{{ command.name }}">{{ anti_forgery() }}<textarea name="arguments">{}</textarea><button>Run registered command</button></form></section>{% endfor %}{% endblock %}"#).unwrap()
        .template("__diagnostics/Result.html",r#"{% extends "__diagnostics/Layout.html" %}{% block body %}<h2>Command result</h2><pre>{{ data }}</pre>{% endblock %}"#).unwrap()
}
struct Runtime {
    config: Diagnostics,
    sessions: OperatorSessions,
    base: String,
    traces: RequestTracing,
    info: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    password: String,
    #[serde(default, rename = "csrf_token")]
    _csrf: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    #[serde(default)]
    tracing: bool,
    #[serde(default, rename = "csrf_token")]
    _csrf: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandForm {
    arguments: String,
    #[serde(default, rename = "csrf_token")]
    _csrf: Option<String>,
}
fn config_error(_: impl std::fmt::Display) -> ConfigurationError {
    ConfigurationError("invalid diagnostics installation".into())
}
fn redirect(path: &str) -> Response {
    let mut response = StatusCode::SEE_OTHER.into_response();
    response
        .headers_mut()
        .insert("location", path.parse().expect("validated diagnostic path"));
    response
}
fn model(runtime: &Runtime) -> Value {
    json!({"base":runtime.base})
}
fn configuration(runtime: &Runtime) -> Value {
    json!({"tracing":runtime.traces.is_enabled(),"trace_capacity":runtime.traces.capacity(),
    "startup_only":["routing","authentication","cryptography","tls","host_limits"],"settings_persisted":false})
}
fn information(app: &Nancy) -> Value {
    let routes:Vec<_>=app.routes.entries.iter().take(256).map(|(_,route)|json!({
        "method":route.description.method.as_str(),"pattern":route.description.normalized_pattern.chars().take(256).collect::<String>(),
        "module":route.description.module_identity,"name":route.description.name,
    })).collect();
    json!({"version":env!("CARGO_PKG_VERSION"),"components":app.environment.component_names().into_iter().take(128).collect::<Vec<_>>(),
        "view_engines":app.environment.get::<Views>().map(|views|views.engine_names()).unwrap_or_default(),
        "routes":routes,"route_count":app.routes.entries.len(),"routes_truncated":app.routes.entries.len()>256,
        "features":{"macros":cfg!(feature="macros"),"tls":cfg!(feature="tls"),"websockets":cfg!(feature="websockets"),"tracing":cfg!(feature="tracing")}})
}
fn with_runtime<F, R>(
    runtime: &Arc<Runtime>,
    handler: F,
) -> impl Fn(&Context<'_>) -> R + Clone + Send + Sync + 'static
where
    F: Fn(&Context<'_>, &Runtime) -> R + Clone + Send + Sync + 'static,
{
    let runtime = runtime.clone();
    move |ctx| handler(ctx, &runtime)
}
fn protected_routes(runtime: Arc<Runtime>) -> Nancy {
    let config = runtime.clone();
    let clear = runtime.clone();
    let logout = runtime.clone();
    let command = runtime.clone();
    Nancy::new(&runtime.config.configuration.path).requires_authentication().validate_csrf()
        .before(|ctx:&Context|(!OperatorSessions::authenticated(ctx)).then_some(StatusCode::UNAUTHORIZED))
        .get("/",with_runtime(&runtime,|ctx,r|ctx.view("__diagnostics/Home.html",model(r))))
        .get("/information",with_runtime(&runtime,|ctx,r|ctx.view("__diagnostics/Information.html",json!({"base":r.base,"data":r.info}))))
        .get("/traces",with_runtime(&runtime,|ctx,r|ctx.view("__diagnostics/Traces.html",json!({"base":r.base,"traces":r.traces.records()}))))
        .get("/configuration",with_runtime(&runtime,|ctx,r|ctx.view("__diagnostics/Configuration.html",json!({"base":r.base,"tracing":r.traces.is_enabled()}))))
        .get("/commands",with_runtime(&runtime,|ctx,r|ctx.view("__diagnostics/Commands.html",json!({"base":r.base,"commands":r.config.commands.values().map(|c|c.information()).collect::<Vec<_>>()}))))
        .get("/api/information",with_runtime(&runtime,|ctx,r| {
            let mut info=r.info.clone();info["host"]=json!(if ctx.extension::<crate::ConnectionInfo>().is_some(){"native_http1"}else{"tower_or_in_memory"});Json(info)
        }))
        .get("/api/traces",with_runtime(&runtime,|_,r|Json(r.traces.records())))
        .get("/api/configuration",with_runtime(&runtime,|_,r|Json(configuration(r))))
        .get("/api/commands",with_runtime(&runtime,|_,r|Json(r.config.commands.values().map(|c|c.information().clone()).collect::<Vec<_>>())))
        .post_async("/configuration",move|ctx:Context<'static>|{let runtime=config.clone();async move{
            let settings=body::<Settings>(&ctx).map_err(|_|failure("invalid_diagnostic_settings",StatusCode::BAD_REQUEST))?;
            runtime.traces.set_enabled(settings.tracing);Ok::<_,RequestError>(redirect(&format!("{}/configuration",runtime.base)))
        }})
        .post("/traces/clear",move||{clear.traces.clear();redirect(&format!("{}/traces",clear.base))})
        .post("/logout",move|ctx:&Context|{logout.sessions.logout(ctx)?;Ok::<_,RequestError>(redirect(&format!("{}/login",logout.base)))})
        .post_async("/commands/{name}",move|ctx:Context<'static>|{let runtime=command.clone();async move{execute(&runtime,ctx).await}})
}
fn body<T: serde::de::DeserializeOwned + 'static>(ctx: &Context<'_>) -> Result<T, RequestError> {
    let (value, xml) = crate::binding::input::<T>(ctx, true)
        .map_err(|error| failure("invalid_diagnostic_input", error.status))?;
    crate::binding::deserialize_mode(value, ctx, xml)
        .map_err(|error| failure("invalid_diagnostic_input", error.status))
}

async fn execute(runtime: &Runtime, ctx: Context<'static>) -> Result<Response, RequestError> {
    let command = runtime
        .config
        .commands
        .get(&ctx.params["name"])
        .ok_or_else(|| failure("unknown_diagnostic_command", StatusCode::NOT_FOUND))?;
    let form = ctx
        .header("content-type")
        .is_some_and(|value| value.starts_with("application/x-www-form-urlencoded"));
    let arguments = if form {
        let form = body::<CommandForm>(&ctx)
            .map_err(|_| failure("invalid_diagnostic_arguments", StatusCode::BAD_REQUEST))?;
        serde_json::from_str(&form.arguments)
            .map_err(|_| failure("invalid_diagnostic_arguments", StatusCode::BAD_REQUEST))?
    } else {
        body::<Value>(&ctx)
            .map_err(|_| failure("invalid_diagnostic_arguments", StatusCode::BAD_REQUEST))?
    };
    let value = command.invoke(arguments, ctx.clone()).await?;
    if let Some(view) = &command.info.view {
        return ctx.view(view, value);
    }
    if form {
        ctx.view(
            "__diagnostics/Result.html",
            json!({"base":runtime.base,"data":value}),
        )
    } else {
        Ok(Json(value).into_response())
    }
}
pub(super) fn build(
    config: &Diagnostics,
    app: &Nancy,
    prefix: &str,
    password: Arc<Password>,
    traces: RequestTracing,
) -> Result<Nancy, ConfigurationError> {
    let sessions = OperatorSessions::new(config, prefix, password).map_err(config_error)?;
    let mut csrf = Csrf::new(config.crypto.clone());
    csrf.cookie.name = format!("{}_csrf", config.configuration.cookie_name);
    csrf.cookie.path = prefix.into();
    csrf.cookie.secure = config.secure;
    csrf.cookie.same_site = SameSite::Strict;
    let runtime = Arc::new(Runtime {
        config: config.clone(),
        sessions: sessions.clone(),
        base: prefix.into(),
        traces,
        info: information(app),
    });
    let login = runtime.clone();
    let login_page = runtime.clone();
    let login_path = format!("{prefix}/login");
    let home_path = prefix.to_owned();
    let pipeline=Pipeline::new().after("diagnostics boundary",move|ctx:&Context,response:&mut Response|{
        if response.status()==StatusCode::UNAUTHORIZED && *ctx.method()==http::Method::GET && ctx.uri().path().trim_end_matches('/')==home_path {
            *response=redirect(&login_path);
        }
        response.headers_mut().insert("cache-control","no-store".parse().unwrap());
        response.headers_mut().insert("content-security-policy","default-src 'none'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'".parse().unwrap());
        response.headers_mut().insert("referrer-policy","no-referrer".parse().unwrap());
        response.headers_mut().insert("x-content-type-options","nosniff".parse().unwrap());
    }).map_err(config_error)?;
    let mut routing = app.configuration.as_ref().clone();
    routing.case_sensitive = false;
    let environment = crate::Environment::builder()
        .replace(TransportConfiguration {
            max_body_bytes: 16384,
        })
        .map_err(config_error)?
        .build()?;
    let mut dashboard = Nancy::new(&config.configuration.path)
        .environment(environment)?
        .routing_config(routing)
        .request_timeout(config.timeout)
        .views(config.views.clone())
        .csrf(csrf)
        .map_err(config_error)?
        .global_authentication(sessions.authentication())
        .global_pipeline(pipeline)
        .validate_csrf()
        .get("/login", move |ctx: &Context| {
            ctx.view("__diagnostics/Login.html", model(&login_page))
        })
        .post_async("/login", move |ctx: Context<'static>| {
            let runtime = login.clone();
            async move {
                let login = body::<Login>(&ctx)
                    .map_err(|_| failure("invalid_diagnostics_login", StatusCode::BAD_REQUEST))?;
                runtime.sessions.login(&ctx, login.password).await?;
                Ok::<_, RequestError>(redirect(&runtime.base))
            }
        })
        .include(protected_routes(runtime));
    if config.secure {
        dashboard = dashboard.global_https(Https::reject());
    }
    if let Some(proxies) = app.environment.get::<crate::TrustedProxies>() {
        dashboard = dashboard.trusted_proxies(proxies.clone());
    }
    if let Some(clock) = &config.clock {
        let clock = clock.clone();
        dashboard = dashboard.security_clock(move || clock.now());
    }
    Ok(dashboard)
}
