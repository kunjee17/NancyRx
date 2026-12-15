use askama::Template;

#[derive(Template)]
#[template(source = "{% if %}", ext = "html")]
struct Invalid;

fn main() {}
