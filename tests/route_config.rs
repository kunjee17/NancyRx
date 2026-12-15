use nancyrx::{
    Browser, Context, MatchInput, Nancy, Parameters, ResolveRequest, RouteCandidate,
    RouteConfiguration, RouteInfo, RouteMatcher, RouteMatcherFactory, RouteResolver, RoutingError,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn nancy_defaults_and_strict_case_slash_policy_remain_isolated() {
    let app = Nancy::new("/api")
        .get("/Hello", || "hello")
        .get("/{file}.txt", || "file");
    let strict = app.clone().routing_config(RouteConfiguration::strict());
    Browser::new(app.clone())
        .get("/API//hello/")
        .send()
        .await
        .unwrap()
        .assert_body("hello");
    Browser::new(app)
        .get("/API/readme.TXT")
        .send()
        .await
        .unwrap()
        .assert_body("file");
    let browser = Browser::new(strict.clone());
    browser
        .get("/api/Hello")
        .send()
        .await
        .unwrap()
        .assert_body("hello");
    for path in ["/API/Hello", "/api/Hello/", "/api/readme.TXT"] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(nancyrx::StatusCode::NOT_FOUND);
    }
    Browser::new(strict.routing_config(RouteConfiguration::default()))
        .get("/API//HELLO/")
        .send()
        .await
        .unwrap()
        .assert_body("hello");
}

#[tokio::test]
async fn base_paths_preserve_original_uri_and_context_expansion() {
    let config = RouteConfiguration {
        application_base: "/app/".into(),
        ..RouteConfiguration::default()
    };
    let browser = Browser::new(Nancy::new("/api").routing_config(config).get(
        "/users/{id}",
        |ctx: &Context| {
            assert_eq!(ctx.application_base(), "/app");
            assert_eq!(ctx.expand_path("~/users"), "/app/users");
            assert_eq!(ctx.route.pattern, "/api/users/{id}");
            assert!(ctx.path().starts_with("/app/"));
            ctx.params["id"].clone()
        },
    ));
    browser
        .get("/app/api//users/42/")
        .send()
        .await
        .unwrap()
        .assert_body("42");
    for path in ["/application/api/users/42", "/api/users/42"] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_status(nancyrx::StatusCode::NOT_FOUND);
    }
}

#[test]
fn snapshots_have_distinct_identities_and_remain_immutable_after_changes() {
    let app = Nancy::new("/").get("/", || "hello");
    let snapshot = app.route_cache();
    assert_eq!(app.clone().route_cache().id(), snapshot.id());
    assert!(!snapshot.is_empty());
    let extended = app.clone().get("/extra", || "extra");
    assert_ne!(extended.route_cache().id(), snapshot.id());
    assert_eq!(snapshot.len(), 1);
    assert_eq!(extended.route_cache().len(), 2);
    assert_eq!(snapshot.descriptions().len(), 1);
    let strict = app.routing_config(RouteConfiguration::strict());
    assert_ne!(strict.route_cache().id(), snapshot.id());
    assert_ne!(Nancy::new("/").route_cache().id(), snapshot.id());
}

struct Aliases(Arc<AtomicUsize>);

#[tokio::test]
async fn default_normalization_treats_empty_optional_segments_as_omitted() {
    let browser = Browser::new(
        Nancy::new("/").get("/users/{id?42}", |ctx: &Context| ctx.params["id"].clone()),
    );
    browser
        .get("/users/")
        .send()
        .await
        .unwrap()
        .assert_body("42");
    browser
        .get("/users//7/")
        .send()
        .await
        .unwrap()
        .assert_body("7");
}
struct AliasMatcher(Arc<dyn RouteMatcher>);
impl RouteMatcher for AliasMatcher {
    fn capture(&self, input: &MatchInput<'_>) -> Option<Parameters> {
        if input.raw_path == "/legacy" {
            let mut params = Parameters::default();
            params.insert("id", "42");
            Some(params)
        } else {
            self.0.capture(input)
        }
    }
}
impl RouteMatcherFactory for Aliases {
    fn compile(
        &self,
        _: &RouteInfo,
        _: &str,
        _: &RouteConfiguration,
        default: Arc<dyn RouteMatcher>,
    ) -> Result<Arc<dyn RouteMatcher>, RoutingError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(Arc::new(AliasMatcher(default)))
    }
}
#[tokio::test]
async fn custom_matchers_compile_once_and_keep_normal_context_and_pipelines() {
    let compiles = Arc::new(AtomicUsize::new(0));
    let app = Nancy::new("/")
        .get("/users/{id}", |ctx: &Context| {
            assert_eq!(ctx.extension::<u32>(), Some(8));
            assert_eq!(ctx.route.pattern, "/users/{id}");
            ctx.params["id"].clone()
        })
        .state(|| 7u32)
        .before(|ctx| {
            ctx.insert(ctx.extension::<u32>().unwrap() + 1);
            None::<nancyrx::StatusCode>
        })
        .matcher(Aliases(compiles.clone()));
    assert_eq!(compiles.load(Ordering::Relaxed), 1);
    let browser = Browser::new(app);
    for path in ["/legacy", "/USERS/42"] {
        browser.get(path).send().await.unwrap().assert_body("42");
    }
    assert_eq!(compiles.load(Ordering::Relaxed), 1);
}

struct PreferCapture;
impl RouteResolver for PreferCapture {
    fn resolve(
        &self,
        _: &ResolveRequest<'_>,
        candidates: &[RouteCandidate<'_>],
    ) -> Result<Vec<usize>, RoutingError> {
        Ok(candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| candidate.route.pattern == "/{id}")
            .map(|(index, _)| index)
            .collect())
    }
}
#[tokio::test]
async fn custom_resolver_selects_candidates_without_bypassing_predicates_or_hooks() {
    let app = Nancy::new("/")
        .get("/fixed", || -> &'static str {
            panic!("unselected literal")
        })
        .get_when(
            "/{id}",
            |ctx| ctx.param("id") == Some("fixed"),
            |ctx: &Context| {
                assert_eq!(ctx.extension::<u32>(), Some(10));
                ctx.params["id"].clone()
            },
        )
        .state(|| 9u32)
        .before(|ctx| {
            ctx.insert(ctx.extension::<u32>().unwrap() + 1);
            None::<nancyrx::StatusCode>
        })
        .resolver(PreferCapture);
    Browser::new(app)
        .get("/fixed")
        .send()
        .await
        .unwrap()
        .assert_body("fixed");
    Browser::new(
        Nancy::new("/")
            .get_when(
                "/{id}",
                |_| false,
                || -> &'static str { panic!("rejected predicate") },
            )
            .resolver(PreferCapture),
    )
    .get("/other")
    .send()
    .await
    .unwrap()
    .assert_status(nancyrx::StatusCode::NOT_FOUND);
}

#[test]
fn invalid_settings_and_normalization_collisions_fail_at_startup() {
    for base in ["relative", "//host", "/app?query"] {
        assert!(
            std::panic::catch_unwind(|| Nancy::new("/").routing_config(RouteConfiguration {
                application_base: base.into(),
                ..RouteConfiguration::default()
            }))
            .is_err()
        );
    }
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/").get("/a", || "a").get("/A", || "A")).is_err()
    );
    assert!(
        std::panic::catch_unwind(|| Nancy::new("/")
            .routing_config(RouteConfiguration::strict())
            .get("/a", || "a")
            .get("/a/", || "slash")
            .routing_config(RouteConfiguration::default()))
        .is_err()
    );
}

struct BadResolver(u8);
impl RouteResolver for BadResolver {
    fn resolve(
        &self,
        _: &ResolveRequest<'_>,
        _: &[RouteCandidate<'_>],
    ) -> Result<Vec<usize>, RoutingError> {
        match self.0 {
            0 => Ok(vec![999]),
            1 => Ok(vec![0, 0]),
            _ => Err(RoutingError("private".into())),
        }
    }
}
#[tokio::test]
async fn invalid_custom_resolution_is_an_empty_500_not_an_unchecked_index() {
    for mode in 0..3 {
        Browser::new(
            Nancy::new("/")
                .get("/", || -> &'static str {
                    panic!("invalid selection reached handler")
                })
                .resolver(BadResolver(mode)),
        )
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(nancyrx::StatusCode::INTERNAL_SERVER_ERROR)
        .assert_body("");
    }
}

#[tokio::test]
async fn regex_case_is_explicit_while_composite_case_follows_configuration() {
    let app = Nancy::new("/")
        .get(r"/regex/(?<name>abc)", || "raw")
        .get("/{file}.txt", || "composite");
    let browser = Browser::new(app);
    browser
        .get("/REGEX/abc")
        .send()
        .await
        .unwrap()
        .assert_body("raw");
    browser
        .get("/REGEX/ABC")
        .send()
        .await
        .unwrap()
        .assert_status(nancyrx::StatusCode::NOT_FOUND);
    browser
        .get("/file.TXT")
        .send()
        .await
        .unwrap()
        .assert_body("composite");
}
