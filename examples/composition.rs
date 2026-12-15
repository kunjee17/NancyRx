use nancyrx::Nancy;

fn greetings() -> Nancy {
    Nancy::new("/greetings")
        .get("/hello", || "Hello!\n")
        .get("/goodbye", || "Goodbye!\n")
}

fn health() -> Nancy {
    Nancy::new("/health").get("/ready", || "Ready\n")
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    Nancy::new("/")
        .get("/", || "Hello, world!\n")
        .include(greetings())
        .include(health())
        .run("127.0.0.1:3000")
        .await
}
