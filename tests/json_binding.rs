use nancyrx::{
    BindingError, Browser, Context, Environment, JsonConfiguration, Method, Nancy, StatusCode,
};
use serde::{Deserialize, Deserializer};
#[derive(Debug, Deserialize, PartialEq)]
struct Item {
    name: String,
    quantity: u16,
}
#[derive(Debug, Deserialize, PartialEq)]
struct Order {
    items: Vec<Item>,
    note: Option<String>,
    enabled: bool,
}
fn app() -> Nancy {
    Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
        let order: Order = ctx.bind()?;
        assert_eq!(order.items[0].name, "rust");
        assert_eq!(order.items[0].quantity, 2);
        assert_eq!(order.note, None);
        assert!(order.enabled);
        Ok("ok".into())
    })
}
#[tokio::test]
async fn json_media_types_nested_models_and_actual_body_consumption() {
    for media in [
        "application/json",
        "text/json",
        "application/vnd.nancy+json",
        "text/example+json",
        "application/json; charset=\"UTF-8\"",
        "APPLICATION/JSON",
        "application/json-seq",
    ] {
        Browser::new(app())
            .request(Method::POST, "/")
            .header("content-type", media)
            .body(r#"{"items":[{"name":"rust","quantity":2}],"note":null,"enabled":true}"#)
            .send()
            .await
            .unwrap()
            .assert_body("ok");
    }
}
#[tokio::test]
async fn primitive_collection_null_and_serde_custom_conversions() {
    #[derive(Deserialize)]
    struct Code(#[serde(deserialize_with = "code")] String);
    fn code<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        let value = String::deserialize(d)?;
        Ok(value.to_uppercase())
    }
    let app = Nancy::new("/")
        .post("/number", |ctx: &Context| {
            ctx.bind::<u32>().map(|n| (n + 1).to_string())
        })
        .post("/list", |ctx: &Context| {
            ctx.bind::<Vec<u32>>().map(|v| v.len().to_string())
        })
        .post("/null", |ctx: &Context| {
            ctx.bind::<Option<Item>>()
                .map(|v| if v.is_none() { "null" } else { "some" })
        })
        .post("/code", |ctx: &Context| ctx.bind::<Code>().map(|v| v.0));
    let browser = Browser::new(app);
    for (path, body, expected) in [
        ("/number", "41", "42"),
        ("/list", "[1,2,3]", "3"),
        ("/null", "null", "null"),
        ("/code", r#""nancy""#, "NANCY"),
    ] {
        browser
            .request(Method::POST, path)
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
}
#[tokio::test]
async fn malformed_empty_truncated_duplicate_and_unsupported_payloads_are_safe_errors() {
    let browser = Browser::new(app());
    for body in [
        "",
        "  ",
        "{",
        "{\"items\":[]",
        "{} trailing",
        "{\"x\":1,\"x\":2}",
        r#"{"Name":"one","name":"two"}"#,
        r#"{"items":[{"name":"secret","quantity":999999}],"enabled":true}"#,
    ] {
        let result = browser
            .request(Method::POST, "/")
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        result.assert_status(StatusCode::BAD_REQUEST);
        assert!(!result.text().unwrap().contains("secret"));
    }
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/json;charset=utf-16")
        .body("{}")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/json")
        .body(vec![255u8])
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
}
#[tokio::test]
async fn exact_byte_and_depth_limits_apply_without_counting_brackets_inside_strings() {
    let env = Environment::builder()
        .set(JsonConfiguration {
            max_body_bytes: 32,
            max_depth: 2,
            ..Default::default()
        })
        .unwrap()
        .build()
        .unwrap();
    let app = Nancy::new("/")
        .environment(env)
        .unwrap()
        .post("/", |ctx: &Context| {
            ctx.bind::<serde_json::Value>().map(|_| "ok")
        });
    let browser = Browser::new(app);
    for (body, status) in [
        (r#"{"a":[1]}"#.to_string(), StatusCode::OK),
        (r#"{"a":[[1]]}"#.to_string(), StatusCode::BAD_REQUEST),
        (format!("\"{}\"", "x".repeat(30)), StatusCode::OK),
        (
            format!("\"{}\"", "x".repeat(31)),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
        (r#"{"a":"[\"{]"}"#.into(), StatusCode::OK),
    ] {
        browser
            .request(Method::POST, "/")
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap()
            .assert_status(status);
    }
    assert!(
        Environment::builder()
            .set(JsonConfiguration {
                max_depth: 129,
                ..Default::default()
            })
            .unwrap()
            .build()
            .is_err()
    );
}
#[tokio::test]
async fn query_and_route_overlay_json_object_fields_and_binding_errors_reach_global_pipeline() {
    let hooks = nancyrx::Pipeline::new()
        .on_error("binding", |ctx, error| {
            assert_eq!(error.stage, nancyrx::ErrorStage::Binding);
            assert!(ctx.extension::<BindingError>().is_some());
            Some(StatusCode::UNPROCESSABLE_ENTITY)
        })
        .unwrap();
    let app = Nancy::new("/")
        .post("/{name}", |ctx: &Context| {
            ctx.bind::<Item>()
                .map(|m| format!("{}:{}", m.name, m.quantity))
        })
        .global_pipeline(hooks);
    let browser = Browser::new(app);
    browser
        .request(Method::POST, "/route?name=query&quantity=3")
        .header("content-type", "application/json")
        .body(r#"{"name":"body","quantity":2}"#)
        .send()
        .await
        .unwrap()
        .assert_body("query:3");
    browser
        .request(Method::POST, "/route")
        .header("content-type", "application/json")
        .body("{")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
}
