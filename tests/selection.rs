use nancyrx::{Browser, Context, Method, Nancy, StatusCode};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn nancy_two_constraint_and_specificity_fixtures_choose_the_expected_route() {
    let browser = Browser::new(
        Nancy::new("/")
            .get("/{value:int}", || "constraint")
            .get("/{value}", || "capture")
            .get("/{rest*}", || "greedy")
            .get("/fixed", || "literal"),
    );
    for (path, expected) in [
        ("/123", "constraint"),
        ("/banana", "capture"),
        ("/fixed", "literal"),
        ("/a/b", "greedy"),
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
}

#[tokio::test]
async fn true_false_and_failing_predicates_have_explicit_outcomes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let app = Nancy::new("/")
        .get("/{id}", || "fallback")
        .get_when(
            "/{id}",
            |ctx| ctx.header("x-choice") == Some("yes"),
            move |ctx: &Context| {
                count.fetch_add(1, Ordering::Relaxed);
                format!("selected {}", ctx.params["id"])
            },
        )
        .get_when(
            "/failure",
            |_| Err::<bool, _>("secret"),
            || -> &'static str { panic!("failing predicate invoked handler") },
        );
    let browser = Browser::new(app);
    browser
        .get("/42")
        .send()
        .await
        .unwrap()
        .assert_body("fallback");
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    browser
        .get("/42")
        .header("x-choice", "yes")
        .send()
        .await
        .unwrap()
        .assert_body("selected 42");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    browser
        .get("/failure")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
}

#[tokio::test]
async fn rejected_candidates_skip_factories_hooks_and_handlers_and_return_404() {
    let app = Nancy::new("/")
        .get_when("/", |_| false, || -> &'static str { panic!("handler ran") })
        .before(|_| -> Option<StatusCode> { panic!("hook ran") })
        .state(|| -> u32 { panic!("factory ran") });
    Browser::new(app)
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn equal_scores_use_later_declarations_inside_a_module_and_stable_module_order() {
    for _ in 0..20 {
        let first = Nancy::new("/")
            .named("first")
            .get_when("/{left}", |_| true, || "older")
            .get_when("/{right}", |_| true, || "newer");
        let second = Nancy::new("/")
            .named("second")
            .get_when("/{value}", |_| true, || "second");
        Browser::new(Nancy::new("/").include(first).include(second))
            .get("/value")
            .send()
            .await
            .unwrap()
            .assert_body("newer");
    }
}

#[test]
fn conditional_ties_are_inspectable_and_unconditional_equivalents_are_rejected() {
    let app =
        Nancy::new("/")
            .get("/{id}", || "fallback")
            .get_when("/{name}", |_| true, || "selected");
    let ties = app.route_ambiguities();
    assert_eq!(ties.len(), 1);
    assert_eq!(ties[0].method, Method::GET);
    assert_eq!(ties[0].first_template, "/{id}");
    assert_eq!(ties[0].second_template, "/{name}");
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/")
            .get("/{id:INT}", || "a")
            .get("/{id:int}", || "b"))
        .is_err()
    );
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/").get_when(
            "/{x?}/{y?}",
            |_| true,
            || "ambiguous variants"
        ))
        .is_err()
    );
}

#[tokio::test]
async fn interleaved_includes_keep_transitive_module_and_declaration_order() {
    let app = Nancy::new("/")
        .get_when("/{one}", |_| true, || "root older")
        .include(Nancy::new("/").get_when("/{two}", |_| true, || "child"))
        .get_when("/{three}", |_| true, || "root newer");
    Browser::new(app)
        .get("/value")
        .send()
        .await
        .unwrap()
        .assert_body("root newer");
}

#[cfg(feature = "macros")]
#[tokio::test]
async fn optional_dsl_supports_conditions_and_generic_verbs() {
    let browser = Browser::new(nancyrx::nancy! { "/" {
        get "/" => "fallback";
        get "/" when |ctx| ctx.header("x-choice")==Some("yes") => "selected";
        post "/{id}" when |ctx| ctx.params.parse::<u32>("id").unwrap().is_some() => |ctx| ctx.params["id"].clone();
    }});
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body("fallback");
    browser
        .get("/")
        .header("x-choice", "yes")
        .send()
        .await
        .unwrap()
        .assert_body("selected");
    browser
        .request(Method::POST, "/42")
        .send()
        .await
        .unwrap()
        .assert_body("42");
}
