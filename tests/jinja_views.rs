use nancyrx::{Browser, Context, JinjaEngine, Nancy, StatusCode, ViewBag, ViewLimits, Views};
use serde_json::json;

#[tokio::test]
async fn migrated_lightweight_templates_cover_values_loops_conditions_null_and_encoding() {
    let views=Views::new().template("Home.html",r#"Hello {{Model.Name}}! {% if Model.Users %}{% for user in Model.Users %}[{{user.Name}}:{{loop.index}}]{% endfor %}{% else %}Empty{% endif %} {% if Model.Missing is none %}null{% endif %}|{{Model.Missing}}|{{Model.Html}}|{{Model.Html|safe}}"#).unwrap();
    let browser=Browser::new(Nancy::new("/").views(views).get("/",|ctx:&Context|ctx.view("Home",json!({"Name":"Frankie","Users":[{"Name":"Bob"},{"Name":"Jim"}],"Missing":null,"Html":"<b>&</b>"}))));
    browser.get("/").send().await.unwrap().assert_body(
        "Hello Frankie! [Bob:1][Jim:2] null|None|&lt;b&gt;&amp;&lt;&#x2f;b&gt;|<b>&</b>",
    );
}
#[tokio::test]
async fn layouts_sections_partials_and_model_propagation_use_engine_features() {
    let views=Views::new().template("Layout.html","<h1>{% block title %}Default{% endblock %}</h1>{% block body %}{% endblock %}").unwrap()
        .template("Home.html","{% extends 'Layout.html' %}{% block title %}{{Model.title}}{% endblock %}{% block body %}{% include 'Part.html' %}{% with Model=Model.child %}{% include 'Part.html' %}{% endwith %}{% endblock %}").unwrap()
        .template("Part.html","[{{Model.name}}]").unwrap();
    Browser::new(Nancy::new("/").views(views).get("/", |ctx: &Context| {
        ctx.view(
            "Home",
            json!({"title":"Users","name":"parent","child":{"name":"child"}}),
        )
    }))
    .get("/")
    .send()
    .await
    .unwrap()
    .assert_body("<h1>Users</h1>[parent][child]");
}
#[tokio::test]
async fn request_helpers_url_expansion_and_antiforgery_are_not_cached() {
    let views=Views::new().template("Home.html",r#"{{url('~/img.png')}}|{{helper('greet',Model.name)}}|{{anti_forgery()}}|{{ViewBag.message}}|{{Context.Request.Method}}"#).unwrap()
        .helper("greet",|ctx,_,name|Ok(format!("{} {name}",ctx.header("x-greeting").unwrap_or("Hi")))).unwrap()
        .helper("AntiForgeryToken",|ctx,_,_|Ok(format!("<input value=\"{}\">",ctx.query.get("token").unwrap_or("missing")))).unwrap();
    let browser = Browser::new(Nancy::new("/").views(views).get("/", |ctx: &Context| {
        ctx.view("Home", json!({"name":"Nancy"}))
    }));
    for (token, greeting) in [("first", "Hello"), ("second", "Bonjour")] {
        browser
            .get("/")
            .query("token", token)
            .header("x-greeting", greeting)
            .extension(ViewBag(json!({"message":"request"})))
            .send()
            .await
            .unwrap()
            .assert_body(format!(
                "&#x2f;img.png|{greeting} Nancy|<input value=\"{token}\">|request|GET"
            ));
    }
}
#[tokio::test]
async fn missing_partials_recursive_includes_and_empty_huge_loops_are_bounded() {
    for source in [
        "{% include 'Missing.html' %}",
        "{% include 'Home.html' %}",
        "{% for n in range(1000000000) %}{% endfor %}",
        "{{helper('absent')}}",
        "{{anti_forgery()}}",
    ] {
        let views = Views::new()
            .limits(ViewLimits {
                max_steps: 1000,
                max_depth: 8,
                ..Default::default()
            })
            .unwrap()
            .template("Home.html", source)
            .unwrap();
        Browser::new(
            Nancy::new("/")
                .views(views)
                .get("/", |ctx: &Context| ctx.view("Home", json!({}))),
        )
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
    }
}
#[tokio::test]
async fn configured_filters_strict_missing_values_and_output_limits_are_respected() {
    let mut env = nancyrx::minijinja::Environment::new();
    env.set_auto_escape_callback(|_| nancyrx::minijinja::AutoEscape::Html);
    env.add_filter("loud", |text: String| text.to_uppercase());
    env.set_undefined_behavior(nancyrx::minijinja::UndefinedBehavior::Strict);
    let views = Views::new()
        .engine(
            "configured",
            JinjaEngine::from_environment(env).extensions(["custom"]),
        )
        .unwrap()
        .template("Home.custom", "{{Model.name|loud}}")
        .unwrap()
        .template("Missing.custom", "{{Model.missing}}")
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .views(views)
            .get("/", |ctx: &Context| {
                ctx.view("Home.custom", json!({"name":"Nancy"}))
            })
            .get("/missing", |ctx: &Context| {
                ctx.view("Missing.custom", json!({}))
            }),
    );
    browser.get("/").send().await.unwrap().assert_body("NANCY");
    browser
        .get("/missing")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR);
    for (limit, status) in [(2, StatusCode::OK), (1, StatusCode::INTERNAL_SERVER_ERROR)] {
        let views = Views::new()
            .limits(ViewLimits {
                max_output_bytes: limit,
                ..Default::default()
            })
            .unwrap()
            .template("Home.html", "Hi")
            .unwrap();
        Browser::new(
            Nancy::new("/")
                .views(views)
                .get("/", |ctx: &Context| ctx.view("Home", json!({}))),
        )
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(status);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shared_compiled_programs_keep_parallel_request_helpers_and_models_separate() {
    let views = Views::new()
        .template("Home.html", "{{Model.name}}/{{helper('request')}}")
        .unwrap()
        .helper("request", |ctx, _, _| {
            Ok(ctx.header("x-request").unwrap_or("absent").into())
        })
        .unwrap();
    let browser = Browser::new(Nancy::new("/").views(views).get("/", |ctx: &Context| {
        ctx.view(
            "Home",
            json!({"name":ctx.query.get("name").unwrap_or("missing")}),
        )
    }));
    let mut tasks = vec![];
    for index in 0..32 {
        let browser = browser.clone();
        tasks.push(tokio::spawn(async move {
            let name = format!("person{index}");
            let request = format!("request{index}");
            browser
                .get("/")
                .query("name", &name)
                .header("x-request", &request)
                .send()
                .await
                .unwrap()
                .assert_body(format!("{name}/{request}"));
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
}

#[tokio::test]
async fn empty_collections_missing_values_default_sections_and_unclosed_tags_are_defined() {
    for (source, expected) in [
        (
            "{% if Model.items %}populated{% else %}empty{% endif %}",
            Some("empty"),
        ),
        ("{{Model.absent | default('fallback')}}", Some("fallback")),
        ("{% block title %}Default{% endblock %}", Some("Default")),
        ("{% if true %}unclosed", None),
    ] {
        let views = Views::new().template("Home.html", source).unwrap();
        let response = Browser::new(
            Nancy::new("/")
                .views(views)
                .get("/", |ctx: &Context| ctx.view("Home", json!({"items":[]}))),
        )
        .get("/")
        .send()
        .await
        .unwrap();
        if let Some(expected) = expected {
            response.assert_body(expected);
        } else {
            response
                .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
                .assert_body("");
        }
    }
}
