//! Literal behavioral translations, with source fixture and parity ID in every failure.
use nancyrx::{Browser, Context, Method, Nancy, RouteConfiguration, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Deserialize)]
struct Corpus {
    reference_sha: String,
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    id: String,
    parity_feature: String,
    source_file: String,
    source_test: String,
    case_sensitive: bool,
    application: String,
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: String,
    expected_status: u16,
    expected_body: Option<String>,
    expected_headers_contain: BTreeMap<String, String>,
}
#[derive(Default, PartialEq, Serialize, Deserialize)]
struct BindingModel {
    #[serde(rename = "StringProperty", default)]
    string_property: String,
    #[serde(rename = "IntProperty", default)]
    int_property: i32,
}
fn application(case: &Case) -> Nancy {
    let app = Nancy::new("/").routing_config(RouteConfiguration {
        case_sensitive: case.case_sensitive,
        ..Default::default()
    });
    match case.application.as_str() {
        "no_root" => return app.get("/notroot", || "foo"),
        "method_only" => {
            return app
                .delete("/", || StatusCode::OK)
                .post("/", || StatusCode::OK);
        }
        "routes" => {}
        other => panic!("unknown corpus application {other}"),
    }
    app.get("/", || "Root")
        .post("/", || "PostRoot")
        .get("/foo", || "SingleLiteral")
        .get("/foo/bar/baz", || "MultipleLiteral")
        .get("/foo/{bar}/plop", |ctx: &Context| {
            format!("Captured {}", ctx.params["bar"])
        })
        .get("/moo/{test?}/moo", |ctx: &Context| {
            format!("OptionalCapture {}", ctx.param("test").unwrap_or("default"))
        })
        .get("/boo/{woo?test}/laa", |ctx: &Context| {
            format!("OptionalCaptureWithDefault {}", ctx.params["woo"])
        })
        .get("/bleh/{test*}", |ctx: &Context| {
            format!("GreedyOnEnd {}", ctx.params["test"])
        })
        .get("/bleh/{test*}/bar", |ctx: &Context| {
            format!("GreedyInMiddle {}", ctx.params["test"])
        })
        .get("/multipleparameters/{file}.{extension}", |ctx: &Context| {
            format!(
                "Multiple parameters {}.{}",
                ctx.params["file"], ctx.params["extension"]
            )
        })
        .get("/capturenodewithliteral/{file}.html", |ctx: &Context| {
            format!("CaptureNodeWithLiteral {}.html", ctx.params["file"])
        })
        .post("/bind", |ctx: &Context| {
            ctx.bind_with::<BindingModel>(nancyrx::BindingConfig::default().exclude("IntProperty"))
                .map(|(model, _)| format!("{}|{}", model.string_property, model.int_property))
        })
        .post_async("/upload", |ctx: Context<'static>| async move {
            ctx.multipart().await.map(|multipart| {
                multipart
                    .files
                    .first()
                    .map(|file| file.bytes().clone())
                    .unwrap_or_default()
            })
        })
}
#[tokio::test]
async fn pinned_nancy_two_fixtures_keep_source_and_parity_contract_in_failure_reports() {
    let corpus: Corpus = serde_json::from_str(include_str!("corpus/nancy-v2.json")).unwrap();
    assert_eq!(
        corpus.reference_sha,
        "dbdbe9428caea06c17d34a507c9216fe35abadc4"
    );
    let inventory: serde_json::Value =
        serde_json::from_str(include_str!("../docs/reference/nancy-v2.json")).unwrap();
    let mut seen = std::collections::HashSet::new();
    for case in corpus.cases {
        assert!(seen.insert(case.id.clone()), "duplicate corpus case");
        assert!(
            inventory["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["id"] == case.parity_feature),
            "unknown parity ID {}",
            case.parity_feature
        );
        let source = format!(
            "https://github.com/NancyFx/Nancy/blob/{}/{}#{}",
            corpus.reference_sha, case.source_file, case.source_test
        );
        let evidence = format!("{} [{}] {source}", case.id, case.parity_feature);
        let browser = Browser::new(application(&case));
        let mut request = browser
            .request(case.method.parse::<Method>().unwrap(), &case.path)
            .body(case.body);
        for (name, value) in &case.headers {
            request = request.header(name, value);
        }
        let result = request.send().await.unwrap();
        assert_eq!(result.status.as_u16(), case.expected_status, "{evidence}");
        if let Some(body) = case.expected_body {
            assert_eq!(result.text().unwrap(), body, "{evidence}");
        }
        for (name, value) in case.expected_headers_contain {
            assert!(
                result
                    .headers
                    .get(&name)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|header| header.contains(&value)),
                "{evidence}: header {name}"
            );
        }
    }
}
