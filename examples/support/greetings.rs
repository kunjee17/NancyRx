use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nancyrx::{Context, Nancy, StatusCode};

pub fn greetings(visits: Arc<AtomicUsize>) -> Nancy {
    Nancy::new("/greetings")
        .before(|ctx| (ctx.header("x-demo-key") != Some("nancy")).then_some(StatusCode::FORBIDDEN))
        .get("/hello/{name}", move |ctx: &Context| {
            let visit = visits.fetch_add(1, Ordering::Relaxed) + 1;
            format!("Hello, {}! Visit {visit}.\n", ctx.params["name"])
        })
}

pub fn application(visits: Arc<AtomicUsize>) -> Nancy {
    let stats = Arc::clone(&visits);
    Nancy::new("/")
        .get("/", || "Hello, world!\n")
        .include(greetings(visits))
        .include(Nancy::new("/stats").get("/", move || {
            format!("Visits: {}\n", stats.load(Ordering::Relaxed))
        }))
}
