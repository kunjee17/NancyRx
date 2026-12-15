use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nancyrx::{Nancy, StatusCode, nancy};

pub fn greetings(visits: Arc<AtomicUsize>) -> Nancy {
    nancy! {
        "/greetings" {
            before => |ctx| {
                (ctx.header("x-demo-key") != Some("nancy"))
                    .then_some(StatusCode::FORBIDDEN)
            };

            get "/hello/{name}" => |ctx| {
                let visit = visits.fetch_add(1, Ordering::Relaxed) + 1;
                format!("Hello, {}! Visit {visit}.\n", ctx.params["name"])
            };
        }
    }
}

pub fn application(visits: Arc<AtomicUsize>) -> Nancy {
    let stats = Arc::clone(&visits);
    nancy! {
        "/" {
            get "/" => "Hello, world!\n";
            include greetings(visits);
            include nancy! {
                "/stats" {
                    get "/" => format!("Visits: {}\n", stats.load(Ordering::Relaxed));
                }
            };
        }
    }
}
