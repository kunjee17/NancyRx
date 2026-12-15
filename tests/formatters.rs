use nancyrx::{
    Browser, Context, IntoResponse, Json, Nancy, Redirect, StatusCode, TextEncoding, Xml,
    attachment, encoded_text, html, redirect, response,
};
use serde::{Deserialize, Serialize};
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Item {
    name: String,
    count: u32,
}
fn item() -> Item {
    Item {
        name: "雪 & <tag>".into(),
        count: 2,
    }
}
#[tokio::test]
async fn explicit_formats_round_trip_and_ignore_accept() {
    let app = Nancy::new("/")
        .get("/json", || Json(item()))
        .get("/xml", || Xml(item()))
        .get("/html", || html("<h1>Hello</h1>"));
    let browser = Browser::new(app);
    let r = browser
        .get("/json")
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    r.assert_header("content-type", "application/json; charset=utf-8");
    assert_eq!(serde_json::from_slice::<Item>(&r.body).unwrap(), item());
    let r = browser
        .get("/xml")
        .header("accept", "application/json")
        .send()
        .await
        .unwrap();
    r.assert_header("content-type", "application/xml; charset=utf-8");
    assert_eq!(
        quick_xml::de::from_str::<Item>(r.text().unwrap()).unwrap(),
        item()
    );
    browser
        .get("/html")
        .send()
        .await
        .unwrap()
        .assert_body("<h1>Hello</h1>")
        .assert_header("content-type", "text/html; charset=utf-8");
}
#[tokio::test]
async fn encoding_redirects_attachments_and_metadata_are_explicit() {
    let browser = Browser::new(
        Nancy::new("/")
            .get("/latin", || encoded_text("café", TextEncoding::Latin1))
            .get("/utf16", || encoded_text("雪🙂", TextEncoding::Utf16Le))
            .get("/utf8", || encoded_text("雪", TextEncoding::Utf8))
            .get("/bad", || encoded_text("雪", TextEncoding::Latin1)),
    );
    browser
        .get("/latin")
        .send()
        .await
        .unwrap()
        .assert_body([99, 97, 102, 233])
        .assert_header("content-type", "text/plain; charset=iso-8859-1");
    browser.get("/utf16").send().await.unwrap().assert_body(
        "雪🙂"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    browser.get("/utf8").send().await.unwrap().assert_body("雪");
    browser
        .get("/bad")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR);
    for (kind, status) in [
        (Redirect::Temporary, 302),
        (Redirect::Permanent, 301),
        (Redirect::SeeOther, 303),
        (Redirect::PreserveMethod, 307),
        (Redirect::PreserveMethodPermanent, 308),
    ] {
        let r = redirect("../users?next=1", kind).unwrap();
        assert_eq!(r.status().as_u16(), status);
        assert_eq!(r.headers()["location"], "../users?next=1");
    }
    assert!(redirect("/bad\r\nx: y", Redirect::Temporary).is_err());
    let r = attachment("data", "résumé\".csv").unwrap();
    let value = r.headers()["content-disposition"].to_str().unwrap();
    assert!(value.contains("filename*=UTF-8''r%C3%A9sum%C3%A9%22.csv"));
    assert!(value.contains("\\\""));
    let r = attachment("data", "../a\r\n.csv").unwrap();
    assert!(
        !r.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .contains('\n')
    );
    let r = response(Json(item()))
        .status(201)
        .content_type("application/vnd.test+json")
        .header("x-format", "explicit")
        .build()
        .unwrap();
    assert_eq!(r.status(), StatusCode::CREATED);
    assert_eq!(r.headers()["content-type"], "application/vnd.test+json");
}
struct Broken;
impl Serialize for Broken {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("secret representation"))
    }
}
#[tokio::test]
async fn serialization_failures_reach_error_pipeline_without_secret_values() {
    let browser = Browser::new(
        Nancy::new("/")
            .get("/json", || Json(Broken))
            .get("/xml", || Xml(Broken))
            .get("/context", |ctx: &Context| ctx.json(&Broken)),
    );
    for path in ["/json", "/xml", "/context"] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
            .assert_body("");
    }
    assert_eq!(nancyrx::text("hello").status(), StatusCode::OK);
    assert_eq!(Json(3).into_response().status(), StatusCode::OK);
}
