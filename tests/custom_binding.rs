use external_module::{ExternalBindingState, ExternalIdentity, ExternalPayload};
use nancyrx::{
    BindingConfig, BindingError, BindingValue, Bindings, Browser, Context, Method, Nancy, Pipeline,
    StatusCode,
};
use serde::{Deserialize, Serialize};
#[tokio::test]
async fn downstream_crate_model_media_alias_converter_and_request_state_compose() {
    let bindings = external_module::install_bindings(Bindings::new()).unwrap();
    let hooks = Pipeline::new()
        .before("seed", |ctx| {
            ctx.insert(ExternalBindingState(7));
            None::<StatusCode>
        })
        .unwrap()
        .after("state", |ctx, _: &mut nancyrx::Response| {
            assert_eq!(ctx.extension::<ExternalBindingState>().unwrap().0, 8);
        })
        .unwrap();
    let app = Nancy::new("/")
        .bindings(bindings)
        .global_pipeline(hooks)
        .post("/identity", |ctx: &Context| {
            ctx.bind_custom::<ExternalIdentity>().map(|m| m.0)
        })
        .post("/payload", |ctx: &Context| {
            ctx.bind::<ExternalPayload>()
                .map(|m| format!("{}:{}", m.name, m.count))
        });
    let browser = Browser::new(app);
    browser
        .request(Method::POST, "/identity")
        .header("x-identity", "nancy")
        .send()
        .await
        .unwrap()
        .assert_body("nancy");
    browser
        .request(Method::POST, "/payload?displayName=query")
        .header("content-type", "application/x-external")
        .body("body|42 widgets")
        .send()
        .await
        .unwrap()
        .assert_body("query:42");
}
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct User {
    name: String,
    id: u32,
}
#[tokio::test]
async fn aliases_naming_and_overrides_preserve_source_precedence_and_unrelated_models() {
    let bindings = Bindings::new()
        .alias::<User>("fullName", "name")
        .unwrap()
        .naming::<User>(|name| name.replace('-', "_"))
        .unwrap()
        .body("application/json", |_| {
            Ok(serde_json::json!({"fullName":"custom body","id":2}))
        })
        .unwrap()
        .model::<u8>(|_| Ok(7))
        .unwrap();
    let app = Nancy::new("/")
        .bindings(bindings)
        .post("/", |ctx: &Context| {
            ctx.bind::<User>().map(|u| format!("{}:{}", u.name, u.id))
        })
        .post("/other", |ctx: &Context| ctx.bind::<String>());
    let browser = Browser::new(app);
    browser
        .request(Method::POST, "/?fullName=query")
        .header("content-type", "application/json")
        .body("ignored")
        .send()
        .await
        .unwrap()
        .assert_body("query:2");
    browser
        .request(Method::POST, "/?fullName=query")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("fullName=form&id=3")
        .send()
        .await
        .unwrap()
        .assert_body("form:3");
    browser
        .request(Method::POST, "/other")
        .header("content-type", "text/json")
        .body(r#""unchanged""#)
        .send()
        .await
        .unwrap()
        .assert_body("unchanged");
    let bindings = Bindings::new()
        .naming::<User>(|name| name.replace('-', "_"))
        .unwrap()
        .alias::<User>("full_name", "name")
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .bindings(bindings)
            .get("/", |ctx: &Context| {
                ctx.bind_query::<User>().map(|u| u.name)
            }),
    )
    .get("/?full-name=Nancy&id=1")
    .send()
    .await
    .unwrap()
    .assert_body("Nancy");
}
#[tokio::test]
async fn duplicate_and_replacement_registration_is_checked_and_clones_are_isolated() {
    let base = Bindings::new().model::<u8>(|_| Ok(1)).unwrap();
    assert!(base.clone().model::<u8>(|_| Ok(2)).is_err());
    assert!(Bindings::new().replace_model::<u8>(|_| Ok(2)).is_err());
    let changed = base.clone().replace_model::<u8>(|_| Ok(2)).unwrap();
    for (bindings, expected) in [(base, "1"), (changed, "2")] {
        Browser::new(
            Nancy::new("/")
                .bindings(bindings)
                .get("/", |ctx: &Context| {
                    ctx.bind_custom::<u8>().map(|v| v.to_string())
                }),
        )
        .get("/")
        .send()
        .await
        .unwrap()
        .assert_body(expected);
    }
    assert!(
        Bindings::new()
            .body("wrong", |_| Ok(BindingValue::Null))
            .is_err()
    );
    let body = Bindings::new()
        .body("application/x-demo", |_| {
            Ok(BindingValue::String("old".into()))
        })
        .unwrap();
    assert!(
        body.clone()
            .body("application/x-demo", |_| Ok(BindingValue::Null))
            .is_err()
    );
    let body = body
        .replace_body("application/x-demo", |_| {
            Ok(BindingValue::String("new".into()))
        })
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .bindings(body)
            .post("/", |ctx: &Context| ctx.bind::<String>()),
    )
    .request(Method::POST, "/")
    .header("content-type", "application/x-demo")
    .body("x")
    .send()
    .await
    .unwrap()
    .assert_body("new");
    assert!(
        Bindings::new()
            .alias::<User>("fullName", "name")
            .unwrap()
            .alias::<User>("FULLNAME", "name")
            .is_err()
    );
    assert!(
        Bindings::new()
            .converter::<User>("id", |_, v| Ok(v))
            .unwrap()
            .converter::<User>("id", |_, v| Ok(v))
            .is_err()
    );
}
#[tokio::test]
async fn converter_specificity_errors_panics_and_missing_model_binders_are_clear() {
    #[derive(Deserialize)]
    struct Row {
        value: u32,
    }
    #[derive(Deserialize)]
    struct Rows {
        items: Vec<Row>,
    }
    let bindings = Bindings::new()
        .converter::<Rows>("items.*.value", |_, _| Ok(1.into()))
        .unwrap()
        .converter::<Rows>("items.0.value", |_, _| Ok(2.into()))
        .unwrap()
        .replace_converter::<Rows>("items.0.value", |_, _| Ok(3.into()))
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .bindings(bindings)
            .post("/", |ctx: &Context| {
                ctx.bind::<Rows>()
                    .map(|r| format!("{}:{}", r.items[0].value, r.items[1].value))
            }),
    )
    .request(Method::POST, "/")
    .header("content-type", "application/json")
    .body(r#"{"items":[{"value":"x"},{"value":"y"}]}"#)
    .send()
    .await
    .unwrap()
    .assert_body("3:1");
    let bindings = Bindings::new()
        .converter::<User>("id", |_, _| Err(BindingError::field("$", "invalid_id")))
        .unwrap();
    let result = Browser::new(
        Nancy::new("/")
            .bindings(bindings)
            .post("/", |ctx: &Context| ctx.bind::<User>().map(|u| u.name)),
    )
    .request(Method::POST, "/")
    .header("content-type", "application/json")
    .body(r#"{"name":"secret","id":"invalid"}"#)
    .send()
    .await
    .unwrap();
    result.assert_status(StatusCode::BAD_REQUEST);
    assert_eq!(
        serde_json::from_slice::<BindingValue>(&result.body).unwrap()["fields"][0]["field"],
        "id"
    );
    assert!(!result.text().unwrap().contains("secret"));
    let app = Nancy::new("/")
        .bindings(
            Bindings::new()
                .model::<ExternalIdentity>(|_| panic!("private panic"))
                .unwrap(),
        )
        .get("/panic", |ctx: &Context| {
            ctx.bind_custom::<ExternalIdentity>().map(|m| m.0)
        })
        .get("/missing", |ctx: &Context| {
            ctx.bind_custom::<bool>().map(|m| m.to_string())
        });
    let browser = Browser::new(app);
    for path in ["/panic", "/missing"] {
        let result = browser.get(path).send().await.unwrap();
        result.assert_status(StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!result.text().unwrap().contains("private panic"));
    }
}
#[tokio::test]
async fn policy_aliases_and_converters_apply_only_to_eligible_updates_and_detect_cycles() {
    let bindings = Bindings::new()
        .alias::<User>("owner", "id")
        .unwrap()
        .converter::<User>("id", |_, _| panic!("excluded converter ran"))
        .unwrap();
    Browser::new(Nancy::new("/").bindings(bindings).post(
        "/",
        |ctx: &Context| -> Result<String, BindingError> {
            let mut user = User {
                id: 7,
                name: "old".into(),
            };
            ctx.bind_to(&mut user, BindingConfig::default().exclude("id"))?;
            assert_eq!(user.id, 7);
            Ok(user.name)
        },
    ))
    .request(Method::POST, "/")
    .header("content-type", "application/json")
    .body(r#"{"owner":"bad","name":"new"}"#)
    .send()
    .await
    .unwrap()
    .assert_body("new");
    let bindings = Bindings::new()
        .model::<User>(|ctx| ctx.bind_query::<User>())
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .bindings(bindings)
            .get("/", |ctx: &Context| ctx.bind::<User>().map(|u| u.name)),
    )
    .get("/?name=query&id=1")
    .send()
    .await
    .unwrap()
    .assert_body("query");
    let bindings = Bindings::new()
        .model::<User>(|ctx| ctx.bind::<User>())
        .unwrap();
    let result = Browser::new(
        Nancy::new("/")
            .bindings(bindings)
            .get("/", |ctx: &Context| ctx.bind::<User>().map(|u| u.name)),
    )
    .get("/")
    .send()
    .await
    .unwrap();
    result.assert_status(StatusCode::INTERNAL_SERVER_ERROR);
    assert!(result.text().unwrap().contains("cyclic_model_binding"));
}

#[tokio::test]
async fn custom_multipart_override_precedes_http_preparation_and_alias_collisions_fail() {
    let bindings = Bindings::new()
        .body("multipart/form-data", |_| {
            Ok(serde_json::json!({"name":"custom","id":1}))
        })
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .bindings(bindings)
            .post("/", |ctx: &Context| ctx.bind::<User>().map(|u| u.name)),
    )
    .request(Method::POST, "/")
    .header("content-type", "multipart/form-data")
    .body("custom format, not MIME parts")
    .send()
    .await
    .unwrap()
    .assert_body("custom");
    let bindings = Bindings::new()
        .alias::<User>("displayName", "name")
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .bindings(bindings)
            .post("/", |ctx: &Context| ctx.bind::<User>().map(|u| u.name)),
    )
    .request(Method::POST, "/")
    .header("content-type", "application/json")
    .body(r#"{"name":"one","displayName":"two","id":1}"#)
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::BAD_REQUEST);
    let app = Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
        let mut user = User {
            name: "kept".into(),
            id: 7,
        };
        let result = ctx.bind_to(&mut user, BindingConfig::default());
        assert_eq!(user.name, "kept");
        Err(result.unwrap_err())
    });
    Browser::new(app)
        .request(Method::POST, "/")
        .header("content-type", "application/json")
        .body(r#"{"name":"one","Name":"two"}"#)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn custom_body_limits_and_callback_panics_stay_in_binding_error_contract() {
    let bindings = Bindings::new()
        .body(
            "application/x-demo",
            |_| -> Result<BindingValue, BindingError> {
                panic!("private callback detail");
            },
        )
        .unwrap();
    let response = Browser::new(
        Nancy::new("/")
            .bindings(bindings)
            .post("/", |ctx: &Context| ctx.bind::<User>().map(|u| u.name)),
    )
    .request(Method::POST, "/")
    .header("content-type", "application/x-demo")
    .body("x")
    .send()
    .await
    .unwrap();
    response.assert_status(StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!response.text().unwrap().contains("private callback detail"));
    let env = nancyrx::Environment::builder()
        .set(nancyrx::BindingConfiguration {
            max_body_bytes: 3,
            ..Default::default()
        })
        .unwrap()
        .build()
        .unwrap();
    let bindings = Bindings::new()
        .body(
            "application/x-demo",
            |_| -> Result<BindingValue, BindingError> {
                panic!("oversized body reached callback");
            },
        )
        .unwrap();
    Browser::new(
        Nancy::new("/")
            .environment(env)
            .unwrap()
            .bindings(bindings)
            .post("/", |ctx: &Context| ctx.bind::<User>().map(|u| u.name)),
    )
    .request(Method::POST, "/")
    .header("content-type", "application/x-demo")
    .body("1234")
    .send()
    .await
    .unwrap()
    .assert_status(StatusCode::PAYLOAD_TOO_LARGE);
}
