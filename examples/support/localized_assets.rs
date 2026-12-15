use hyper::body::Bytes;
use nancyrx::{
    Context, Cultures, Favicon, Nancy, ResourceError, StaticContent, TextResources, Views,
};
use serde_json::json;
pub fn application() -> Result<Nancy, ResourceError> {
    let cultures = Cultures::new(["en", "fr"], "en")?.path_culture();
    let texts = TextResources::new("en")?
        .insert("en", "greeting", "Hello")?
        .insert("fr", "greeting", "Bonjour")?;
    let views=Views::new().template("Layout.html","<!doctype html><link rel=\"stylesheet\" href=\"{{url('~/assets/app.css')}}\"><main>{% block body %}{% endblock %}</main>")
        .and_then(|views|views.template("Home.html","{% extends 'Layout.html' %}{% block body %}<h1>{{text('greeting')}} {{Model.framework}}</h1>{% endblock %}"))
        .map_err(|_|ResourceError("invalid example views".into()))?;
    let content = StaticContent::empty().favicon(Favicon::Disabled).embedded(
        "/assets",
        vec![(
            "app.css".into(),
            Bytes::from_static(b"body { font-family: sans-serif; }"),
        )],
    )?;
    Ok(Nancy::new("/")
        .static_content(content)?
        .cultures(cultures)
        .text_resources(texts)
        .views(views)
        .get("/", |ctx: &Context| {
            ctx.view("Home", json!({"framework":"NancyRx"}))
        }))
}
