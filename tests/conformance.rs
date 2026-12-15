use http_body_util::BodyExt;
use hyper::Request;
use nancyrx::{Context, Nancy};
use tower::ServiceExt;

#[tokio::test]
async fn baseline_golden_request_response_contracts() {
    let app = Nancy::new("/")
        .get("/", || "Hello, world!\n")
        .get("/hello/{name}", |ctx: &Context| {
            format!("Hello, {}!\n", ctx.params["name"])
        });
    for line in include_str!("fixtures/nancy-v2/core.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 5, "invalid golden fixture: {line}");
        let request = Request::builder()
            .method(fields[1])
            .uri(fields[2])
            .body(())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(
            response.status().as_u16(),
            fields[3].parse::<u16>().unwrap(),
            "{}",
            fields[0]
        );
        if fields[4] != "*" {
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(body, fields[4].replace("\\n", "\n"), "{}", fields[0]);
        }
    }
}
