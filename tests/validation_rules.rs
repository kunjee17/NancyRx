use nancyrx::{
    Browser, Context, Method, Nancy, Rules, StatusCode, TextRule, ValidationContext,
    ValidationError, ValidationRegistrationError, ValidationResult, Validator, Validators,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Input {
    name: String,
    score: f64,
}
async fn submit(registry: Validators, value: Value) -> (StatusCode, Value) {
    let r = Browser::new(
        Nancy::new("/")
            .validators(registry)
            .post_validated("/", |_: Input| "ok"),
    )
    .request(Method::POST, "/")
    .header("content-type", "application/json")
    .body(value.to_string())
    .send()
    .await
    .unwrap();
    (
        r.status,
        serde_json::from_slice(&r.body).unwrap_or(Value::Null),
    )
}
fn register(rules: Rules<Input>) -> Validators {
    Validators::new().register("input", rules).unwrap()
}

#[tokio::test]
async fn declarative_and_fluent_rules_have_identical_boundary_behavior() {
    let declarative = Rules::<Input>::new()
        .text_field(
            "name",
            |u| &u.name,
            [TextRule::Required, TextRule::Length { min: 2, max: 4 }],
        )
        .unwrap()
        .range("score", |u| u.score, 0., 10.)
        .unwrap();
    let fluent = Rules::<Input>::new()
        .required("name", |u| &u.name)
        .length("name", |u| &u.name, 2, 4)
        .unwrap()
        .range("score", |u| u.score, 0., 10.)
        .unwrap();
    assert_eq!(declarative.descriptions(), fluent.descriptions());
    for value in [
        json!({"name":"","score":-1}),
        json!({"name":" ","score":11}),
        json!({"name":"é🙂","score":0}),
        json!({"name":"abcd","score":10}),
        json!({"name":"abcde","score":5}),
    ] {
        let a = submit(register(declarative.clone()), value.clone()).await;
        let b = submit(register(fluent.clone()), value.clone()).await;
        assert_eq!(a, b);
        let expected = if ["é🙂", "abcd"].contains(&value["name"].as_str().unwrap()) {
            StatusCode::OK
        } else {
            StatusCode::UNPROCESSABLE_ENTITY
        };
        assert_eq!(a.0, expected);
        if value["name"] == "" {
            assert_eq!(a.1["errors"].as_array().unwrap().len(), 3);
        }
    }
}

#[tokio::test]
async fn patterns_match_entire_input_and_empty_values_require_an_explicit_required_rule() {
    let rules = Rules::<Input>::new()
        .text_field("name", |u| &u.name, [TextRule::Pattern("[0-9]+".into())])
        .unwrap();
    for (name, status) in [
        ("123", StatusCode::OK),
        ("", StatusCode::OK),
        ("a123", StatusCode::UNPROCESSABLE_ENTITY),
        ("123\n", StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        assert_eq!(
            submit(register(rules.clone()), json!({"name":name,"score":1}))
                .await
                .0,
            status
        );
    }
    assert_eq!(rules.descriptions()[0].parameters["pattern"], "[0-9]+");
    let multiline = Rules::<Input>::new()
        .pattern("name", |u| &u.name, "(?m)[0-9]+")
        .unwrap();
    assert_eq!(
        submit(register(multiline), json!({"name":"x\n123","score":1}))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn invalid_rule_configuration_fails_at_startup_and_nan_fails_at_runtime() {
    assert!(
        Rules::<Input>::new()
            .length("name", |u| &u.name, 3, 2)
            .is_err()
    );
    assert!(
        Rules::<Input>::new()
            .pattern("name", |u| &u.name, "(")
            .is_err()
    );
    assert!(
        Rules::<Input>::new()
            .text_field("name", |u| &u.name, [TextRule::Length { min: 3, max: 2 }])
            .is_err()
    );
    assert!(
        Rules::<Input>::new()
            .range("score", |u| u.score, 2., 1.)
            .is_err()
    );
    assert!(
        Rules::<Input>::new()
            .range("score", |u| u.score, f64::NAN, 1.)
            .is_err()
    );
    let registry = register(
        Rules::<Input>::new()
            .range("score", |u| u.score, 0., 1.)
            .unwrap(),
    );
    let browser = Browser::new(
        Nancy::new("/")
            .validators(registry)
            .get("/", |ctx: &Context| {
                ctx.validate(&Input {
                    name: String::new(),
                    score: f64::NAN,
                })
            }),
    );
    browser
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        submit(
            register(Rules::<Input>::new()),
            json!({"name":"","score":1})
        )
        .await
        .0,
        StatusCode::OK
    );
}

#[derive(Deserialize)]
struct Address {
    city: String,
}
#[derive(Deserialize)]
struct Profile {
    address: Address,
    previous: Vec<Address>,
    optional: Option<Address>,
    active: bool,
}
fn address() -> Rules<Address> {
    Rules::new().required("city", |a: &Address| &a.city)
}
#[tokio::test]
async fn nested_optional_collection_conditional_and_custom_model_rules_compose() {
    let rules = Rules::<Profile>::new()
        .nested("address", |p| &p.address, address())
        .each("previous", |p| &p.previous, address())
        .optional("optional", |p| p.optional.as_ref(), address())
        .when(
            |p, _| p.active,
            Rules::new().required_option("optional", |p: &Profile| p.optional.as_ref()),
        )
        .include(Rules::new().rule(
            "$",
            "agreement",
            "Addresses must agree",
            |p: &Profile, ctx| {
                assert_eq!(ctx.request.header("x-rule-context"), Some("yes"));
                p.previous.first().is_none_or(|a| a.city == p.address.city)
            },
        ))
        .custom(|p, _| {
            ValidationResult::new(if p.active {
                vec![ValidationError::model("custom", "Custom model error")]
            } else {
                vec![]
            })
        })
        .message("ADDRESS.CITY", "required", "Please enter a city");
    let registry = Validators::new()
        .register("profile", rules.clone())
        .unwrap();
    let descriptions = registry.describe::<Profile>();
    assert!(descriptions.iter().any(|d| d.field == "previous.*.city"));
    assert_eq!(
        descriptions
            .iter()
            .find(|d| d.field == "address.city")
            .unwrap()
            .message,
        "Please enter a city"
    );
    let browser = Browser::new(
        Nancy::new("/")
            .validators(registry)
            .post_validated("/", |_: Profile| "ok"),
    );
    for (value, fields) in [
        (
            json!({"address":{"city":""},"previous":[{"city":""},{"city":"X"}],"optional":null,"active":true}),
            vec!["address.city", "previous.0.city", "optional", "$"],
        ),
        (
            json!({"address":{"city":"X"},"previous":[{"city":"Y"}],"optional":{"city":""},"active":false}),
            vec!["optional.city", "$"],
        ),
        (
            json!({"address":{"city":"X"},"previous":[],"optional":null,"active":false}),
            vec![],
        ),
    ] {
        let r = browser
            .request(Method::POST, "/")
            .header("content-type", "application/json")
            .header("x-rule-context", "yes")
            .body(value.to_string())
            .send()
            .await
            .unwrap();
        if fields.is_empty() {
            r.assert_status(StatusCode::OK);
            continue;
        }
        r.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        let report: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(
            report["errors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["field"].as_str().unwrap())
                .collect::<Vec<_>>(),
            fields
        );
        if fields[0] == "address.city" {
            assert_eq!(report["errors"][0]["message"], "Please enter a city");
        }
    }
    assert_eq!(rules.descriptions(), rules.clone().descriptions());
}

#[tokio::test]
async fn external_registration_custom_trait_adapters_and_missing_validator_diagnostics() {
    use external_module::{ExternalPayload, install_validators};
    struct Independent;
    impl Validator<ExternalPayload> for Independent {
        fn validate(&self, value: &ExternalPayload, _: &ValidationContext) -> ValidationResult {
            ValidationResult::new(if value.count.is_multiple_of(2) {
                vec![]
            } else {
                vec![ValidationError::new("count", "even", "Even count required")]
            })
        }
    }
    let registered = install_validators(Validators::new())
        .unwrap()
        .register("independent", Independent)
        .unwrap();
    assert_eq!(registered.describe::<ExternalPayload>().len(), 3);
    assert!(registered.describe::<Input>().is_empty());
    for (registry, status) in [
        (Validators::new(), StatusCode::INTERNAL_SERVER_ERROR),
        (registered, StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let r = Browser::new(
            Nancy::new("/")
                .validators(registry)
                .post_validated("/", |_: ExternalPayload| "ok"),
        )
        .request(Method::POST, "/")
        .header("content-type", "application/json")
        .body(r#"{"name":"","count":101}"#)
        .send()
        .await
        .unwrap();
        r.assert_status(status);
        let report: Value = serde_json::from_slice(&r.body).unwrap();
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            assert_eq!(report["code"], "missing_validator");
        } else {
            assert_eq!(report["errors"].as_array().unwrap().len(), 4);
            assert_eq!(report["errors"][0]["message"], "External name is required");
        }
    }
}

#[test]
fn descriptions_are_checked_and_registry_replacement_updates_metadata() {
    struct Broken;
    impl Validator<Input> for Broken {
        fn validate(&self, _: &Input, _: &ValidationContext) -> ValidationResult {
            ValidationResult::default()
        }
        fn describe(&self) -> Vec<nancyrx::RuleDescription> {
            panic!("private")
        }
    }
    let error = Validators::new().register("broken", Broken).err().unwrap();
    assert_eq!(
        error,
        ValidationRegistrationError("validator description panicked".into())
    );
    let registry = register(Rules::new().required("name", |u: &Input| &u.name));
    let replacement = registry
        .clone()
        .replace("input", Rules::<Input>::new())
        .unwrap();
    assert_eq!(registry.describe::<Input>().len(), 1);
    assert!(replacement.describe::<Input>().is_empty());
}
