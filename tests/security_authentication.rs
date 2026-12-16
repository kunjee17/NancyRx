use base64::{Engine as _, engine::general_purpose::STANDARD};
use nancyrx::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
fn basic(prompt: BasicPrompt) -> Authentication {
    BasicAuthentication::new("a\"b\\c", |username, password| {
        Ok((username == "user" && password == "pass:word")
            .then(|| Principal::authenticated(username)))
    })
    .unwrap()
    .prompt(prompt)
    .authentication()
}
#[tokio::test]
async fn basic_parsing_preserves_password_colons_and_rejects_malformed_credentials() {
    let browser = Browser::new(
        Nancy::new("/")
            .authentication(basic(BasicPrompt::Always))
            .requires_authentication()
            .get("/", |ctx: &Context| {
                ctx.user().subject().unwrap().to_owned()
            }),
    );
    let valid = format!("bAsIc {}", STANDARD.encode("user:pass:word"));
    browser
        .get("/")
        .header("authorization", &valid)
        .send()
        .await
        .unwrap()
        .assert_body("user");
    for header in [
        "Basic",
        "Basic !!!",
        "Basic dXNlcg==",
        "Basic Og==",
        "Basic /w==",
        "BasicBasic dXNlcjpwYXNzOndvcmQ=",
        "Bearer abc",
        "Basic dXNlcjpiYWQ=",
    ] {
        browser
            .get("/")
            .header("authorization", header)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::UNAUTHORIZED)
            .assert_header(
                "www-authenticate",
                "Basic realm=\"a\\\"b\\\\c\", charset=\"UTF-8\"",
            );
    }
    browser
        .get("/")
        .header("authorization", &valid)
        .header("authorization", &valid)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNAUTHORIZED);
    assert!(BasicAuthentication::new("", |_, _| Ok(None)).is_err());
    assert!(BasicAuthentication::new("realm\r\n", |_, _| Ok(None)).is_err());
}
#[tokio::test]
async fn basic_prompt_policies_and_app_scope_match_nancy_semantics() {
    for prompt in [
        BasicPrompt::Always,
        BasicPrompt::Never,
        BasicPrompt::NonAjax,
    ] {
        let browser = Browser::new(
            Nancy::new("/")
                .global_authentication(basic(prompt))
                .get("/public", || "public")
                .include(
                    Nancy::new("/private")
                        .get("/", || "private")
                        .requires_authentication(),
                ),
        );
        browser
            .get("/public")
            .send()
            .await
            .unwrap()
            .assert_body("public");
        for ajax in [false, true] {
            let request = browser.get("/private");
            let request = if ajax {
                request.header("x-requested-with", "XMLHttpRequest")
            } else {
                request
            };
            let response = request.send().await.unwrap();
            response.assert_status(StatusCode::UNAUTHORIZED);
            assert_eq!(
                response.headers.contains_key("www-authenticate"),
                prompt == BasicPrompt::Always || (prompt == BasicPrompt::NonAjax && !ajax)
            );
        }
    }
}
#[tokio::test]
async fn async_resolvers_are_isolated_and_first_authenticated_identity_wins() {
    let later = Arc::new(AtomicUsize::new(0));
    let copy = later.clone();
    let first = Authentication::stateless(|ctx| async move {
        tokio::task::yield_now().await;
        Ok(ctx
            .header("authorization")
            .filter(|value| *value == "Bearer demo")
            .map(|_| Principal::authenticated("bearer")))
    });
    let second = Authentication::stateless(move |_| {
        let copy = copy.clone();
        async move {
            copy.fetch_add(1, Ordering::SeqCst);
            Ok(Some(Principal::authenticated("second")))
        }
    });
    let app = Nancy::new("/")
        .get("/public", |ctx: &Context| {
            ctx.user().is_authenticated().to_string()
        })
        .include(
            Nancy::new("/api")
                .authentication(first)
                .authentication(second)
                .requires_authentication()
                .get("/", |ctx: &Context| {
                    ctx.user().subject().unwrap().to_owned()
                }),
        );
    let browser = Browser::new(app);
    browser
        .get("/api")
        .header("authorization", "Bearer demo")
        .send()
        .await
        .unwrap()
        .assert_body("bearer");
    assert_eq!(later.load(Ordering::SeqCst), 0);
    browser
        .get("/api")
        .send()
        .await
        .unwrap()
        .assert_body("second");
    assert_eq!(later.load(Ordering::SeqCst), 1);
    browser
        .get("/public")
        .send()
        .await
        .unwrap()
        .assert_body("false");
    browser
        .get("/api")
        .extension(Principal::authenticated("upstream"))
        .send()
        .await
        .unwrap()
        .assert_body("upstream");
}
#[tokio::test]
async fn resolver_errors_and_panics_do_not_echo_secrets() {
    for panic in [false, true] {
        let authentication = Authentication::stateless(move |_| async move {
            if panic {
                panic!("provider failure");
            }
            Err(SecurityError("secret-password"))
        });
        let app = Nancy::new("/")
            .global_authentication(authentication)
            .get("/", || "must not run")
            .global_pipeline(
                Pipeline::new()
                    .on_error("observe", |_: &Context, error: &RequestError| {
                        Some(error.message.clone())
                    })
                    .unwrap(),
            );
        let response = Browser::new(app)
            .get("/")
            .header("authorization", "secret-password")
            .send()
            .await
            .unwrap();
        response.assert_body("authentication_unavailable");
    }
}
#[tokio::test]
async fn slow_authentication_obeys_request_cancellation() {
    struct Finished(Arc<AtomicUsize>);
    impl Drop for Finished {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let dropped = Arc::new(AtomicUsize::new(0));
    let copy = dropped.clone();
    let app = Nancy::new("/")
        .request_timeout(std::time::Duration::from_millis(20))
        .global_authentication(Authentication::stateless(move |_| {
            let copy = copy.clone();
            async move {
                let _guard = Finished(copy);
                std::future::pending::<()>().await;
                Ok(None)
            }
        }))
        .get("/", || "never");
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
}
