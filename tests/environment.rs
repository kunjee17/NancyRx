use nancyrx::{
    Browser, ComponentConfiguration, ConfigurationError, Context, DiagnosticsConfiguration,
    Environment, EnvironmentBuilder, JsonConfiguration, Nancy, RouteConfiguration,
    TraceConfiguration, ViewConfiguration, XmlConfiguration,
};
#[derive(Clone)]
struct Custom(u32);
impl ComponentConfiguration for Custom {
    fn validate(&self) -> Result<(), ConfigurationError> {
        if self.0 == 0 {
            Err(ConfigurationError("custom must be positive".into()))
        } else {
            Ok(())
        }
    }
}
#[test]
fn defaults_and_explicit_overrides_have_checked_missing_and_duplicate_semantics() {
    let env = Environment::builder()
        .set(Custom(42))
        .unwrap()
        .build()
        .unwrap();
    assert_eq!(env.require::<Custom>().unwrap().0, 42);
    assert!(!env.require::<JsonConfiguration>().unwrap().retain_casing);
    assert!(!env.require::<XmlConfiguration>().unwrap().encoding_enabled);
    assert!(!env.require::<ViewConfiguration>().unwrap().runtime_updates);
    assert!(!env.require::<TraceConfiguration>().unwrap().enabled);
    assert!(!env.require::<DiagnosticsConfiguration>().unwrap().enabled);
    assert!(
        EnvironmentBuilder::empty()
            .build()
            .unwrap()
            .require::<Custom>()
            .is_err()
    );
    assert!(
        Environment::builder()
            .set(Custom(1))
            .unwrap()
            .set(Custom(2))
            .is_err()
    );
    assert_eq!(
        Environment::builder()
            .set(Custom(1))
            .unwrap()
            .replace(Custom(2))
            .unwrap()
            .build()
            .unwrap()
            .require::<Custom>()
            .unwrap()
            .0,
        2
    );
    assert!(EnvironmentBuilder::empty().replace(Custom(2)).is_err());
}
#[test]
fn default_providers_do_not_replace_user_values_and_validation_precedes_requests() {
    let env = EnvironmentBuilder::empty()
        .set(Custom(9))
        .unwrap()
        .provide_default(|| -> Custom { panic!("override must skip provider") })
        .unwrap()
        .build()
        .unwrap();
    assert_eq!(env.require::<Custom>().unwrap().0, 9);
    assert!(
        EnvironmentBuilder::empty()
            .provide_default(|| Custom(1))
            .unwrap()
            .provide_default(|| Custom(2))
            .is_err()
    );
    assert!(
        Environment::builder()
            .set(Custom(0))
            .unwrap()
            .build()
            .is_err()
    );
    assert!(
        Environment::builder()
            .set(JsonConfiguration {
                max_body_bytes: 0,
                ..Default::default()
            })
            .unwrap()
            .build()
            .is_err()
    );
    assert!(
        Environment::builder()
            .set(RouteConfiguration {
                application_base: "relative".into(),
                ..Default::default()
            })
            .unwrap()
            .build()
            .is_err()
    );
}
#[tokio::test]
async fn immutable_environments_and_routing_overrides_are_application_local() {
    let env = Environment::builder()
        .set(Custom(7))
        .unwrap()
        .set(RouteConfiguration::strict())
        .unwrap()
        .build()
        .unwrap();
    let app = Nancy::new("/")
        .environment(env)
        .unwrap()
        .get("/Hello", |ctx: &Context| {
            ctx.environment().require::<Custom>().unwrap().0.to_string()
        });
    Browser::new(app.clone())
        .get("/Hello")
        .send()
        .await
        .unwrap()
        .assert_body("7");
    Browser::new(app)
        .get("/hello")
        .send()
        .await
        .unwrap()
        .assert_status(nancyrx::StatusCode::NOT_FOUND);
    let other = Nancy::new("/")
        .environment(
            Environment::builder()
                .set(Custom(8))
                .unwrap()
                .build()
                .unwrap(),
        )
        .unwrap()
        .get("/Hello", |ctx: &Context| {
            ctx.environment().require::<Custom>().unwrap().0.to_string()
        });
    Browser::new(other)
        .get("/hello")
        .send()
        .await
        .unwrap()
        .assert_body("8");
    assert!(
        Nancy::new("/")
            .environment(EnvironmentBuilder::empty().build().unwrap())
            .is_err()
    );
}
