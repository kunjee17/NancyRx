use nancyrx::{
    Browser, Context, CultureFormatting, Cultures, Nancy, StatusCode, TextResources, Views,
};
use serde_json::json;
mod example {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/support/localized_assets.rs"
    ));
}

#[tokio::test]
async fn public_localized_assets_example_serves_pages_and_packaged_css() {
    let browser = Browser::new(example::application().unwrap());
    for (path, greeting) in [("/", "Hello"), ("/fr/", "Bonjour")] {
        let response = browser.get(path).send().await.unwrap();
        assert!(
            response
                .text()
                .unwrap()
                .contains(&format!("{greeting} NancyRx"))
        );
    }
    browser
        .get("/assets/app.css")
        .send()
        .await
        .unwrap()
        .assert_header("content-type", "text/css")
        .assert_body("body { font-family: sans-serif; }");
}
#[tokio::test]
async fn resources_fall_back_from_exact_to_parent_to_default_and_preserve_missing_values() {
    let texts = TextResources::new("en")
        .unwrap()
        .json(
            "en",
            r#"{"exact":"default","parent":"default","fallback":"default"}"#,
        )
        .unwrap()
        .insert("fr", "parent", "parent")
        .unwrap()
        .insert("fr-CA", "exact", "exact")
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .text_resources(texts)
            .cultures(Cultures::new(["en", "fr-CA"], "en").unwrap())
            .get("/{key}", |ctx: &Context| {
                ctx.text(ctx.param("key").unwrap())
                    .map(|value| value.unwrap_or_else(|| "missing".into()))
            }),
    );
    for (key, expected) in [
        ("exact", "exact"),
        ("parent", "parent"),
        ("fallback", "default"),
        ("missing", "missing"),
    ] {
        browser
            .get(&format!("/{key}"))
            .header("accept-language", "fr-CA")
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn parallel_cultures_select_localized_views_text_helpers_and_number_settings() {
    let cultures = Cultures::new(["en", "fr"], "en")
        .unwrap()
        .formatting(
            "fr",
            CultureFormatting {
                decimal_separator: ',',
                group_separator: ' ',
                ..Default::default()
            },
        )
        .unwrap();
    let texts = TextResources::new("en")
        .unwrap()
        .insert("en", "greeting", "Hello <Nancy>")
        .unwrap()
        .insert("fr", "greeting", "Bonjour <Nancy>")
        .unwrap();
    let views = Views::new()
        .template(
            "Home.html",
            "{{text('greeting')}}|{{Context.Culture}}|{{Model.amount}}",
        )
        .unwrap()
        .template(
            "Home-fr.html",
            "FR:{{text('greeting')}}|{{Context.Culture}}|{{Model.amount}}",
        )
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .cultures(cultures)
            .text_resources(texts)
            .views(views)
            .get("/", |ctx: &Context| {
                ctx.view(
                    "Home",
                    json!({"amount":ctx.culture().format_decimal("12.30".parse().unwrap())}),
                )
            }),
    );
    let mut tasks = vec![];
    for index in 0..24 {
        let browser = browser.clone();
        tasks.push(tokio::spawn(async move {
            let (culture, expected) = if index % 2 == 0 {
                ("en", "Hello &lt;Nancy&gt;|en|12.30")
            } else {
                ("fr", "FR:Bonjour &lt;Nancy&gt;|fr|12,30")
            };
            browser
                .get("/")
                .header("accept-language", culture)
                .send()
                .await
                .unwrap()
                .assert_body(expected);
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
}
#[tokio::test]
async fn custom_providers_and_formatting_use_existing_minijinja_and_html_escaping() {
    let texts = TextResources::new("en")
        .unwrap()
        .insert("en", "greeting", "Hello {{name}}!")
        .unwrap()
        .provider("database", |_: &Context, culture: &str, key: &str| {
            Ok((key == "db" && culture == "fr").then(|| "Database text".into()))
        })
        .unwrap();
    let views = Views::new()
        .template("Home.html", "<p>{{Model.message}}</p>")
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .cultures(Cultures::new(["en", "fr"], "en").unwrap())
            .text_resources(texts)
            .views(views)
            .get("/", |ctx: &Context| {
                ctx.format_text("greeting", &json!({"name":"<Nancy>"}))
                    .and_then(|message| ctx.view("Home", json!({"message":message})))
            })
            .get("/db", |ctx: &Context| {
                ctx.text("db").map(|text| text.unwrap_or_default())
            }),
    );
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("<p>Hello &lt;Nancy&gt;!</p>");
    browser
        .get("/db")
        .header("accept-language", "fr")
        .send()
        .await
        .unwrap()
        .assert_body("Database text");
}
#[tokio::test]
async fn provider_failures_invalid_formats_and_output_limits_do_not_expose_sources() {
    let texts = TextResources::new("en")
        .unwrap()
        .insert("en", "invalid", "{% if %}private-source")
        .unwrap()
        .insert("en", "huge", "{{value}}")
        .unwrap()
        .insert("en", "loop", "{% for n in range(1000000000) %}{% endfor %}")
        .unwrap()
        .provider("failure", |_: &Context, _: &str, key: &str| {
            if key == "panic" {
                panic!("private database detail")
            }
            Ok((key == "oversized").then(|| "x".repeat(16385)))
        })
        .unwrap();
    let browser = Browser::new(Nancy::new("/").text_resources(texts).get(
        "/{key}",
        |ctx: &Context| {
            let key = ctx.param("key").unwrap();
            if matches!(key, "panic" | "oversized") {
                ctx.text(key).map(|value| value.unwrap_or_default())
            } else {
                ctx.format_text(key, &json!({"value":"x".repeat(65537)}))
            }
        },
    ));
    for key in ["invalid", "huge", "loop", "missing", "panic", "oversized"] {
        browser
            .get(&format!("/{key}"))
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
            .assert_body("");
    }
}
#[test]
fn text_resource_configuration_rejects_invalid_keys_documents_and_duplicate_entries() {
    assert!(TextResources::new("../en").is_err());
    assert!(
        TextResources::new("en")
            .unwrap()
            .json("en", r#"{"a":42}"#)
            .is_err()
    );
    assert!(
        TextResources::new("en")
            .unwrap()
            .insert("en", "", "text")
            .is_err()
    );
    assert!(
        TextResources::new("en")
            .unwrap()
            .insert("en", "a", "one")
            .unwrap()
            .insert("en", "a", "two")
            .is_err()
    );
    assert!(
        TextResources::new("en")
            .unwrap()
            .insert("en", "a", &"x".repeat(16385))
            .is_err()
    );
}
