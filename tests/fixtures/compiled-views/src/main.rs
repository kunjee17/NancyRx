use askama::Template;
use nancyrx::{Browser, Context, ErrorStage, Nancy, RequestError, Views, negotiate};

#[derive(serde::Serialize)]
struct PersonModel {
    name: String,
}
#[derive(Template)]
#[template(path = "home.html")]
struct Page<'a> {
    person: &'a PersonModel,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let views = Views::new()
        .precompiled_typed::<PersonModel>("Person.html", |person, _| {
            Page { person }
                .render()
                .map_err(|_| RequestError::new(ErrorStage::Rendering, "compiled_view_failed"))
        })
        .unwrap()
        .template("Runtime.html", "<p>Hello {{ Model.name }}!</p>")
        .unwrap();
    let browser = Browser::new(
        Nancy::new("/")
            .views(views)
            .get("/", |ctx: &Context| {
                ctx.view_model(PersonModel {
                    name: "Nancy".into(),
                })
            })
            .get("/negotiated", || {
                negotiate(PersonModel {
                    name: "Nancy".into(),
                })
            })
            .get("/runtime", |ctx: &Context| {
                ctx.view(
                    "Runtime",
                    PersonModel {
                        name: "Nancy".into(),
                    },
                )
            }),
    );
    let compiled = browser.get("/").send().await.unwrap();
    compiled.assert_body("<p>Hello Nancy!</p>");
    let runtime = browser.get("/runtime").send().await.unwrap();
    assert_eq!(compiled.body, runtime.body);
    browser
        .get("/negotiated")
        .header("accept", "text/html")
        .send()
        .await
        .unwrap()
        .assert_body(&compiled.body);
    println!("compiled views: explicit, negotiated and runtime outputs match");
}
