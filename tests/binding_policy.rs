use nancyrx::{
    BindingConfig, BindingConfiguration, BindingError, Browser, CollectionUpdate, Context,
    Environment, Method, Nancy, StatusCode,
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
struct Address {
    server_id: u32,
    city: String,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
struct Item {
    id: u32,
    title: String,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
struct User {
    id: u32,
    name: String,
    age: u8,
    active: bool,
    note: Option<String>,
    address: Address,
    items: Vec<Item>,
}
fn existing() -> User {
    User {
        id: 7,
        name: "old".into(),
        age: 0,
        active: false,
        note: None,
        address: Address {
            server_id: 99,
            city: "old-city".into(),
        },
        items: vec![
            Item {
                id: 10,
                title: "first".into(),
            },
            Item {
                id: 20,
                title: "second".into(),
            },
        ],
    }
}
#[tokio::test]
async fn no_overwrite_fills_typed_defaults_and_preserves_existing_values() {
    let app = Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
        let mut user = existing();
        let report = ctx.bind_to(&mut user, BindingConfig::no_overwrite())?;
        assert_eq!(user.id, 7);
        assert_eq!(user.name, "old");
        assert_eq!(user.age, 42);
        assert!(user.active);
        assert_eq!(user.note, Some("".into()));
        assert!(report.skipped_fields.contains(&"name".into()));
        assert!(report.changed_fields.contains(&"age".into()));
        Ok("ok".into())
    });
    Browser::new(app)
        .request(Method::POST, "/")
        .header("content-type", "application/json")
        .body(r#"{"id":9,"name":"new","age":42,"active":true,"note":""}"#)
        .send()
        .await
        .unwrap()
        .assert_body("ok");
}
#[tokio::test]
async fn body_only_without_body_is_noop_and_rich_body_ignores_query_and_route() {
    let app = Nancy::new("/").post("/{id}", |ctx: &Context| -> Result<String, BindingError> {
        let mut user = existing();
        let report = ctx.bind_to(
            &mut user,
            BindingConfig {
                body_only: true,
                ..Default::default()
            }
            .exclude("id"),
        )?;
        assert_eq!(user.id, 7);
        if ctx.body().is_empty() {
            assert_eq!(user.name, "old");
            assert!(report.changed_fields.is_empty());
        } else {
            assert_eq!(user.name, "body");
        }
        Ok("ok".into())
    });
    let browser = Browser::new(app);
    browser
        .request(Method::POST, "/999?name=query")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
    browser
        .request(Method::POST, "/999?name=query")
        .header("content-type", "application/json")
        .body(r#"{"name":"body","id":111}"#)
        .send()
        .await
        .unwrap()
        .assert_body("ok");
}
#[tokio::test]
async fn exclusions_protect_server_fields_from_every_enabled_source_before_conversion() {
    let app = Nancy::new("/").post("/{id}", |ctx: &Context| -> Result<String, BindingError> {
        let mut user = existing();
        ctx.bind_to(
            &mut user,
            BindingConfig::default().exclude("id").exclude("age"),
        )?;
        assert_eq!(user.id, 7);
        assert_eq!(user.age, 0);
        Ok(user.name)
    });
    let browser = Browser::new(app);
    for (path, media, body, expected) in [
        ("/999?name=query&age=bad", "", "", "query"),
        (
            "/999?id=888",
            "application/x-www-form-urlencoded",
            "id=bad&name=form&age=bad",
            "form",
        ),
        (
            "/999?id=888",
            "application/json",
            r#"{"id":"bad","name":"json","age":"bad"}"#,
            "json",
        ),
        (
            "/999?id=888",
            "application/xml",
            "<User><id>bad</id><name>xml</name><age>bad</age></User>",
            "xml",
        ),
        (
            "/999?id=888",
            "multipart/form-data; boundary=X",
            "--X\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nmultipart\r\n--X\r\nContent-Disposition: form-data; name=\"id\"\r\n\r\nbad\r\n--X--\r\n",
            "multipart",
        ),
    ] {
        let mut request = browser.request(Method::POST, path).body(body);
        if !media.is_empty() {
            request = request.header("content-type", media);
        }
        request.send().await.unwrap().assert_body(expected);
    }
}
#[tokio::test]
async fn nested_exclusions_allow_lists_and_collection_policy_preserve_unmentioned_data() {
    for replace in [false, true] {
        let app = Nancy::new("/").post("/", move |ctx: &Context| -> Result<String, BindingError> {
            let mut user = existing();
            let mut config = BindingConfig::default()
                .exclude("items.*.id")
                .exclude("address.server_id");
            if replace {
                config.collections = CollectionUpdate::Replace;
            }
            ctx.bind_to(&mut user, config)?;
            assert_eq!(user.address.server_id, 99);
            assert_eq!(user.address.city, "new-city");
            assert_eq!(user.items[0].id, 10);
            assert_eq!(user.items[0].title, "new-first");
            assert_eq!(user.items.len(), if replace { 1 } else { 2 });
            Ok("ok".into())
        });
        Browser::new(app).request(Method::POST,"/").header("content-type","application/json").body(r#"{"address":{"server_id":1,"city":"new-city"},"items":[{"id":1,"title":"new-first"}]}"#).send().await.unwrap().assert_body("ok");
    }
    let app = Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
        let mut user = existing();
        ctx.bind_to(
            &mut user,
            BindingConfig::default().allow_only(["name", "address.city"]),
        )?;
        assert_eq!(user.id, 7);
        assert_eq!(user.age, 0);
        assert_eq!(user.name, "new");
        assert_eq!(user.address.city, "new-city");
        Ok("ok".into())
    });
    Browser::new(app)
        .request(Method::POST, "/")
        .header("content-type", "application/json")
        .body(r#"{"id":999,"age":99,"name":"new","address":{"server_id":1,"city":"new-city"}}"#)
        .send()
        .await
        .unwrap()
        .assert_body("ok");
}
#[tokio::test]
async fn indexed_partial_updates_keep_other_rows_and_reject_gaps_atomically() {
    let app = Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
        let mut user = existing();
        ctx.bind_to(&mut user, BindingConfig::default().exclude("id"))?;
        assert_eq!(user.items[0].title, "first");
        assert_eq!(user.items[1].id, 20);
        assert_eq!(user.items[1].title, "changed");
        Ok("ok".into())
    });
    let browser = Browser::new(app);
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("items_1.title=changed&items[1].id=999")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("items[9].title=gap")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
}
#[tokio::test]
async fn normal_failure_is_atomic_and_ignore_errors_returns_a_report_of_valid_partial_changes() {
    for ignore in [false, true] {
        let app = Nancy::new("/").post("/", move |ctx: &Context| -> Result<String, BindingError> {
            let mut user = existing();
            let before = user.clone();
            let result = ctx.bind_to(
                &mut user,
                BindingConfig {
                    ignore_errors: ignore,
                    ..Default::default()
                },
            );
            if ignore {
                let report = result?;
                assert_eq!(user.name, "valid");
                assert_eq!(user.age, 0);
                assert_eq!(report.ignored_errors[0].field, "age");
                Ok("partial".into())
            } else {
                assert_eq!(user, before);
                Err(result.unwrap_err())
            }
        });
        Browser::new(app)
            .request(Method::POST, "/")
            .header("content-type", "application/json")
            .body(r#"{"age":"99999","name":"valid"}"#)
            .send()
            .await
            .unwrap()
            .assert_status(if ignore {
                StatusCode::OK
            } else {
                StatusCode::BAD_REQUEST
            });
    }
}
#[tokio::test]
async fn ignored_rich_body_errors_respect_body_only_and_never_ignore_security_limits() {
    for body_only in [false, true] {
        let app = Nancy::new("/").post("/", move |ctx: &Context| -> Result<String, BindingError> {
            let mut user = existing();
            let report = ctx.bind_to(
                &mut user,
                BindingConfig {
                    ignore_errors: true,
                    body_only,
                    ..Default::default()
                },
            )?;
            assert_eq!(user.name, if body_only { "old" } else { "query" });
            assert_eq!(report.ignored_errors[0].code, "invalid_json");
            Ok("ok".into())
        });
        Browser::new(app)
            .request(Method::POST, "/?name=query")
            .header("content-type", "application/json")
            .body("{")
            .send()
            .await
            .unwrap()
            .assert_body("ok");
    }
    let env = Environment::builder()
        .set(BindingConfiguration {
            max_fields: 2,
            ..Default::default()
        })
        .unwrap()
        .build()
        .unwrap();
    let app = Nancy::new("/")
        .environment(env)
        .unwrap()
        .post("/", |ctx: &Context| {
            let mut user = existing();
            ctx.bind_to(
                &mut user,
                BindingConfig {
                    ignore_errors: true,
                    ..Default::default()
                },
            )
            .map(|_| "ok")
        });
    Browser::new(app)
        .request(Method::POST, "/")
        .header("content-type", "application/json")
        .body(r#"{"age":2,"name":"new","active":true}"#)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE);
}
#[tokio::test]
async fn default_models_absent_optional_captures_and_lossy_serde_models_do_not_lose_state() {
    let app = Nancy::new("/")
        .post("/{id?}", |ctx: &Context| -> Result<String, BindingError> {
            let mut user = existing();
            let report = ctx.bind_to(&mut user, BindingConfig::default())?;
            assert_eq!(user.id, 7);
            assert!(report.changed_fields.is_empty());
            Ok("kept".into())
        })
        .post("/new", |ctx: &Context| -> Result<String, BindingError> {
            let (user, report) = ctx.bind_with::<User>(BindingConfig::default())?;
            assert_eq!(user.name, "Nancy");
            assert_eq!(user.age, 0);
            assert_eq!(report.changed_fields, ["name"]);
            Ok("new".into())
        });
    let browser = Browser::new(app);
    browser
        .request(Method::POST, "/")
        .send()
        .await
        .unwrap()
        .assert_body("kept");
    browser
        .request(Method::POST, "/new")
        .header("content-type", "application/json")
        .body(r#"{"name":"Nancy"}"#)
        .send()
        .await
        .unwrap()
        .assert_body("new");
    #[derive(Default, Serialize, Deserialize, PartialEq)]
    struct Lossy {
        name: String,
        #[serde(skip)]
        secret: String,
    }
    let app = Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
        let mut model = Lossy {
            name: "old".into(),
            secret: "server-secret".into(),
        };
        let result = ctx.bind_to(&mut model, BindingConfig::default().exclude("secret"));
        assert_eq!(model.secret, "server-secret");
        assert_eq!(model.name, "old");
        Err(result.unwrap_err())
    });
    Browser::new(app)
        .request(Method::POST, "/")
        .header("content-type", "application/json")
        .body(r#"{"name":"new"}"#)
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR);
}
