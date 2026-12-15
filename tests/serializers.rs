use nancyrx::{Bindings, Browser, Context, Nancy, Serializers, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Date {
    year: u32,
}
#[tokio::test]
async fn custom_domain_representations_round_trip_through_explicit_binding_adapter() {
    let serializers = Serializers::new()
        .converter::<Date>(|_, date| Ok(json!({"year":format!("year:{}",date.year)})))
        .unwrap();
    let bindings = Bindings::new()
        .converter::<Date>("year", |_, value| {
            Ok(json!(
                value
                    .as_str()
                    .and_then(|s| s.strip_prefix("year:"))
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap()
            ))
        })
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .serializers(serializers)
            .bindings(bindings)
            .get("/", |ctx: &Context| ctx.json(&Date { year: 2026 }))
            .post("/", |ctx: &Context| {
                ctx.bind::<Date>().map(|date| date.year.to_string())
            }),
    );
    let r = browser.get("/").send().await.unwrap();
    r.assert_body(r#"{"year":"year:2026"}"#);
    browser
        .request(nancyrx::Method::POST, "/")
        .header("content-type", "application/json")
        .body(r.body)
        .send()
        .await
        .unwrap()
        .assert_body("2026");
}
#[tokio::test]
async fn serializers_are_selected_by_media_and_clone_overrides_remain_isolated() {
    let original = Serializers::new()
        .serializer("text/custom", |_, value| {
            Ok(format!("custom:{value}").into_bytes())
        })
        .unwrap();
    let changed = original
        .clone()
        .replace_serializer("application/json", |_, _| {
            Ok(b"{\"override\":true}".to_vec())
        })
        .unwrap();
    assert!(
        original
            .clone()
            .serializer("application/json", |_, _| Ok(vec![]))
            .is_err()
    );
    assert!(
        original
            .clone()
            .replace_serializer("text/missing", |_, _| Ok(vec![]))
            .is_err()
    );
    assert!(
        original
            .clone()
            .serializer("bad\n", |_, _| Ok(vec![]))
            .is_err()
    );
    for (registry, body) in [(original, r#"{"a":1}"#), (changed, r#"{"override":true}"#)] {
        let browser = Browser::new(
            Nancy::new("/")
                .serializers(registry)
                .get("/", |ctx: &Context| ctx.json(&json!({"a":1})))
                .get("/custom", |ctx: &Context| {
                    ctx.environment()
                        .get::<Serializers>()
                        .unwrap()
                        .render(ctx, &3, "text/custom")
                })
                .get("/missing", |ctx: &Context| {
                    ctx.environment()
                        .get::<Serializers>()
                        .unwrap()
                        .render(ctx, &3, "text/none")
                }),
        );
        browser.get("/").send().await.unwrap().assert_body(body);
        browser
            .get("/custom")
            .send()
            .await
            .unwrap()
            .assert_body("custom:3")
            .assert_header("content-type", "text/custom; charset=utf-8");
        browser
            .get("/missing")
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::INTERNAL_SERVER_ERROR);
    }
}
#[tokio::test]
async fn converters_replacement_cycles_and_panics_have_bounded_failures() {
    let original = Serializers::new()
        .converter::<Date>(|_, date| Ok(json!(date.year)))
        .unwrap();
    assert!(
        original
            .clone()
            .converter::<Date>(|_, _| Ok(Value::Null))
            .is_err()
    );
    assert!(
        Serializers::new()
            .replace_converter::<Date>(|_, _| Ok(Value::Null))
            .is_err()
    );
    let changed = original
        .replace_converter::<Date>(|_, _| Ok(json!("replacement")))
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .serializers(changed)
            .get("/", |ctx: &Context| ctx.json(&Date { year: 2026 })),
    )
    .get("/")
    .send()
    .await
    .unwrap()
    .assert_body("\"replacement\"");
    for registry in [
        Serializers::new()
            .converter::<Date>(|ctx, date| {
                ctx.json(date)?;
                Ok(Value::Null)
            })
            .unwrap(),
        Serializers::new()
            .converter::<Date>(|_, _| panic!("secret converter"))
            .unwrap(),
        Serializers::new()
            .replace_serializer("application/json", |_, _| panic!("secret serializer"))
            .unwrap(),
    ] {
        let browser = Browser::new(
            Nancy::new("/")
                .serializers(registry)
                .get("/", |ctx: &Context| ctx.json(&Date { year: 2026 })),
        );
        for _ in 0..2 {
            browser
                .get("/")
                .send()
                .await
                .unwrap()
                .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
                .assert_body("");
        }
    }
}
#[tokio::test]
async fn serde_naming_null_enums_collections_and_xml_wire_contracts() {
    #[derive(Serialize)]
    enum Choice {
        Ready,
        Data(u8),
    }
    #[derive(Serialize)]
    struct Wire {
        #[serde(rename = "displayName")]
        name: String,
        missing: Option<u32>,
        values: Vec<Choice>,
    }
    let browser = Browser::new(
        Nancy::new("/")
            .get("/", |ctx: &Context| {
                ctx.json(&Wire {
                    name: "Nancy".into(),
                    missing: None,
                    values: vec![Choice::Ready, Choice::Data(2)],
                })
            })
            .get("/xml", |ctx: &Context| ctx.xml(&Date { year: 2026 })),
    );
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body(r#"{"displayName":"Nancy","missing":null,"values":["Ready",{"Data":2}]}"#);
    browser
        .get("/xml")
        .send()
        .await
        .unwrap()
        .assert_body("<model><year>2026</year></model>");
}
