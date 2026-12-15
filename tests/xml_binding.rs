use nancyrx::{
    BindingError, Browser, Context, Environment, Method, Nancy, StatusCode, XmlConfiguration,
};
use serde::{Deserialize, Serialize};
#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Item {
    #[serde(rename = "@id")]
    id: u32,
    name: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Order {
    #[serde(rename = "item")]
    items: Vec<Item>,
    note: String,
}
#[tokio::test]
async fn nested_collections_attributes_round_trip_and_media_selection() {
    let original = Order {
        items: vec![
            Item {
                id: 1,
                name: "Nancy".into(),
            },
            Item {
                id: 2,
                name: "Rust & Tower".into(),
            },
        ],
        note: "ok".into(),
    };
    let xml = quick_xml::se::to_string(&original).unwrap();
    for media in [
        "application/xml",
        "text/xml",
        "application/vnd.nancy+xml; charset=utf-8",
        "APPLICATION/XML",
    ] {
        let expected = original.items.len();
        let app = Nancy::new("/").post("/", move |ctx: &Context| -> Result<String, BindingError> {
            let order: Order = ctx.bind()?;
            assert_eq!(order.items.len(), expected);
            assert_eq!(order.items[1].name, "Rust & Tower");
            assert_eq!(order.note, "ok");
            Ok("ok".into())
        });
        Browser::new(app)
            .request(Method::POST, "/")
            .header("content-type", media)
            .body(xml.clone())
            .send()
            .await
            .unwrap()
            .assert_body("ok");
    }
    let app = Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
        let order: Order = ctx.bind()?;
        assert_eq!(order.items.len(), 1);
        Ok("ok".into())
    });
    Browser::new(app)
        .request(Method::POST, "/")
        .header("content-type", "application/xml")
        .body("<Order><item id=\"1\"><name>Nancy</name></item><note>ok</note></Order>")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
}
#[tokio::test]
async fn namespace_local_names_text_cdata_empty_values_and_custom_serde_mapping() {
    #[derive(Deserialize)]
    struct Label {
        #[serde(rename = "@kind")]
        kind: String,
        #[serde(rename = "$text")]
        text: String,
    }
    #[derive(Deserialize)]
    struct Model {
        label: Label,
        empty: String,
    }
    let app = Nancy::new("/")
        .post("/", |ctx: &Context| -> Result<String, BindingError> {
            let model: Model = ctx.bind()?;
            assert_eq!(model.label.kind, "tag");
            assert_eq!(model.label.text, "Nancy & Rust");
            assert_eq!(model.empty, "");
            Ok("ok".into())
        })
        .post("/number", |ctx: &Context| {
            ctx.bind::<u16>().map(|n| n.to_string())
        });
    let browser = Browser::new(app);
    browser.request(Method::POST,"/").header("content-type","application/xml").body("<?xml version=\"1.0\" encoding=\"UTF-8\"?><x:root xmlns:x=\"urn:nancy\"><x:label kind=\"tag\"><![CDATA[Nancy & Rust]]></x:label><x:empty/></x:root>")
        .send().await.unwrap().assert_body("ok");
    browser
        .request(Method::POST, "/number")
        .header("content-type", "text/xml")
        .body("<number>&#52;&#50;</number>")
        .send()
        .await
        .unwrap()
        .assert_body("42");
}
#[tokio::test]
async fn malformed_truncated_missing_and_multiple_roots_return_safe_field_errors() {
    let app = Nancy::new("/").post("/", |ctx: &Context| {
        ctx.bind::<Item>().map(|item| item.name)
    });
    let browser = Browser::new(app);
    for body in [
        "",
        " ",
        "<Item>",
        "<Item><name>x</Item>",
        "<Item/>",
        "<Item/><Item/>",
        "text<Item/>",
        "<Item/>text",
        "<Item>&unknown;</Item>",
        "<Item>&#0;</Item>",
        "<Item id=\"1\" id=\"2\"/>",
    ] {
        browser
            .request(Method::POST, "/")
            .header("content-type", "application/xml")
            .body(body)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::BAD_REQUEST);
    }
    let result = browser
        .request(Method::POST, "/")
        .header("content-type", "application/xml")
        .body("<Item id=\"1\"/>")
        .send()
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&result.body).unwrap();
    assert_eq!(value["fields"][0]["field"], "name");
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/xml")
        .body(vec![255u8])
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
}
#[tokio::test]
async fn dtd_external_file_network_and_expansion_entities_are_rejected_before_conversion() {
    let app = Nancy::new("/").post("/", |ctx: &Context| {
        ctx.bind::<serde_json::Value>().map(|_| "must reject")
    });
    let browser = Browser::new(app);
    for body in [
        "<!DOCTYPE x SYSTEM 'file:///etc/passwd'><x/>",
        "<!DOCTYPE x SYSTEM 'http://127.0.0.1:1/secret'><x/>",
        "<!DOCTYPE x [<!ENTITY a 'many'><!ENTITY b '&a;&a;&a;'>]><x>&b;</x>",
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?><x/>",
        "<x>\0</x>",
    ] {
        let result = browser
            .request(Method::POST, "/")
            .header("content-type", "application/xml")
            .body(body)
            .send()
            .await
            .unwrap();
        result.assert_status(StatusCode::BAD_REQUEST);
        assert!(!result.text().unwrap().contains("passwd"));
        assert!(!result.text().unwrap().contains("secret"));
    }
}
#[tokio::test]
async fn xml_byte_depth_limits_and_object_query_overlays_are_enforced() {
    let env = Environment::builder()
        .set(XmlConfiguration {
            max_body_bytes: 64,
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
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/xml")
        .body("<x><y/></x>")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/xml")
        .body("<x><y><z/></y></x>")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/xml")
        .body(format!("<x>{}</x>", "a".repeat(58)))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE);
    let app = Nancy::new("/").post("/", |ctx: &Context| {
        ctx.bind::<Item>().map(|item| item.name)
    });
    Browser::new(app)
        .request(Method::POST, "/?name=query")
        .header("content-type", "application/xml")
        .body("<Item id=\"1\"><name>body</name></Item>")
        .send()
        .await
        .unwrap()
        .assert_body("query");
    assert!(
        Environment::builder()
            .set(XmlConfiguration {
                max_depth: 129,
                ..Default::default()
            })
            .unwrap()
            .build()
            .is_err()
    );
}
