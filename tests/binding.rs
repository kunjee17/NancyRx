use nancyrx::{
    BindingConfiguration, BindingError, Browser, Context, Environment, Method, Nancy, StatusCode,
};
use serde::Deserialize;
#[derive(Debug, Deserialize, PartialEq)]
struct User {
    name: String,
    age: u8,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    note: Option<String>,
}
#[tokio::test]
async fn source_precedence_is_form_then_query_then_route_and_boolean_checkbox_is_supported() {
    let app = Nancy::new("/").post("/{name}", |ctx: &Context| -> Result<String, BindingError> {
        let user: User = ctx.bind()?;
        Ok(format!(
            "{}:{}:{}:{:?}",
            user.name, user.age, user.enabled, user.note
        ))
    });
    let browser = Browser::new(app);
    browser
        .request(Method::POST, "/route?name=query&age=3")
        .header(
            "content-type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body("name=form&age=42&enabled=on&note=")
        .send()
        .await
        .unwrap()
        .assert_body("form:42:true:Some(\"\")");
    browser
        .request(
            Method::POST,
            "/route?name=query&age=3&enabled=true&enabled=false",
        )
        .send()
        .await
        .unwrap()
        .assert_body("query:3:true:None");
    browser
        .request(Method::POST, "/route?age=3&enabled=off")
        .send()
        .await
        .unwrap()
        .assert_body("route:3:false:None");
}
#[derive(Debug, Deserialize, PartialEq)]
struct Nested {
    user: User,
    tags: Vec<String>,
    numbers: Vec<i32>,
}
#[tokio::test]
async fn nested_repeated_comma_and_indexed_lists_have_stable_order() {
    let app = Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
        let value: Nested = ctx.bind()?;
        assert_eq!(value.user.name, "Nancy");
        assert_eq!(value.user.age, 2);
        assert_eq!(value.tags, ["rust", "tower"]);
        assert_eq!(value.numbers, [1, 2, 3]);
        Ok("ok".into())
    });
    Browser::new(app)
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("user.name=Nancy&user[age]=2&tags[]=rust&tags[]=tower&numbers=1%2C2%2C3")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
    for body in [
        "name[7]=seven&age[7]=7&name[2]=two&age[2]=2",
        "name_7=seven&age_7=7&name_2=two&age_2=2",
    ] {
        let app = Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
            let users: Vec<User> = ctx.bind()?;
            assert_eq!(users.iter().map(|u| u.age).collect::<Vec<_>>(), [2, 7]);
            Ok("ok".into())
        });
        Browser::new(app)
            .request(Method::POST, "/")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .unwrap()
            .assert_body("ok");
    }
    #[derive(Deserialize)]
    struct Rows {
        items: Vec<User>,
    }
    let app = Nancy::new("/").post("/", |ctx: &Context| -> Result<String, BindingError> {
        let rows: Rows = ctx.bind()?;
        assert_eq!(rows.items.len(), 2);
        assert_eq!(rows.items[1].name, "seven");
        Ok("ok".into())
    });
    Browser::new(app)
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("items[7].name=seven&items[7].age=7&items_2.name=two&items_2.age=2")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
}
#[tokio::test]
async fn missing_empty_overflow_and_encoding_failures_are_safe_and_field_specific() {
    let app = Nancy::new("/").post("/", |ctx: &Context| ctx.bind::<User>().map(|_| "ok"));
    let browser = Browser::new(app);
    for (body, field, code) in [
        ("name=Nancy", "age", "required"),
        ("name=&age=", "age", "invalid_value"),
        ("name=Nancy&age=99999", "age", "invalid_value"),
        ("name=secret&age=%FF", "age", "invalid_encoding"),
        ("name=secret&age=%Q0", "age", "invalid_encoding"),
        (
            "name=secret&age=2&enabled=maybe",
            "enabled",
            "invalid_boolean",
        ),
    ] {
        let result = browser
            .request(Method::POST, "/")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .unwrap();
        result
            .assert_status(StatusCode::BAD_REQUEST)
            .assert_header("content-type", "application/json");
        let value: serde_json::Value = serde_json::from_slice(&result.body).unwrap();
        assert_eq!(value["fields"][0]["field"], field);
        assert_eq!(value["fields"][0]["code"], code);
        assert!(!result.text().unwrap().contains("secret"));
    }
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("name=&age=2")
        .send()
        .await
        .unwrap()
        .assert_body("ok");
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(vec![255u8])
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    browser
        .request(Method::POST, "/?age=%ff")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
}
#[tokio::test]
async fn nested_conversion_errors_keep_a_single_correct_field_path_and_native_names_ignore_ascii_case()
 {
    #[derive(Deserialize)]
    struct Model {
        user: User,
    }
    let app = Nancy::new("/").post("/", |ctx: &Context| {
        ctx.bind::<Model>().map(|m| m.user.name)
    });
    let browser = Browser::new(app);
    let result = browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("User.Name=Nancy&User.Age=999")
        .send()
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&result.body).unwrap();
    assert_eq!(value["fields"][0]["field"], "user.age");
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("USER.NAME=Nancy&USER.AGE=2")
        .send()
        .await
        .unwrap()
        .assert_body("Nancy");
}
#[tokio::test]
async fn field_collection_depth_body_and_index_limits_reject_ambiguous_or_excessive_inputs() {
    let env = Environment::builder()
        .set(BindingConfiguration {
            max_body_bytes: 128,
            max_fields: 3,
            max_depth: 2,
            max_collection: 2,
        })
        .unwrap()
        .build()
        .unwrap();
    let app = Nancy::new("/")
        .post("/", |ctx: &Context| {
            ctx.bind::<serde_json::Value>().map(|_| "ok")
        })
        .environment(env)
        .unwrap();
    let browser = Browser::new(app);
    for body in [
        "a=1&a.b=2",
        "Age=1&age=2",
        "a[0]tail=x",
        "a[b][c]=x",
        "a_65536=x",
        "a=1&a=2&a=3",
        "a=1&b=2&c=3&d=4",
        "=x",
        "a[=x",
    ] {
        browser
            .request(Method::POST, "/")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .unwrap()
            .assert_status(StatusCode::BAD_REQUEST);
    }
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("x".repeat(129))
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE);
    browser
        .request(Method::POST, "/")
        .header(
            "content-type",
            "application/x-www-form-urlencoded;charset=utf-16",
        )
        .body("a=x")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::BAD_REQUEST);
    browser
        .request(Method::POST, "/")
        .header("content-type", "application/octet-stream")
        .body("a=x")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert!(
        Environment::builder()
            .set(BindingConfiguration {
                max_depth: 65,
                ..Default::default()
            })
            .unwrap()
            .build()
            .is_err()
    );
}
#[tokio::test]
async fn explicit_source_binding_and_error_pipeline_use_the_same_contract() {
    #[derive(Deserialize)]
    struct Name {
        name: String,
    }
    let hooks = nancyrx::Pipeline::new()
        .on_error("binding", |ctx, error| {
            assert_eq!(error.stage, nancyrx::ErrorStage::Binding);
            assert!(ctx.extension::<BindingError>().is_some());
            Some(StatusCode::UNPROCESSABLE_ENTITY)
        })
        .unwrap();
    let app = Nancy::new("/")
        .post("/{name}", |ctx: &Context| -> Result<String, BindingError> {
            let route: Name = ctx.bind_route()?;
            let query: Name = ctx.bind_query()?;
            let form: Name = ctx.bind_form()?;
            Ok(format!("{}/{}/{}", route.name, query.name, form.name))
        })
        .post("/invalid", |ctx: &Context| ctx.bind::<User>().map(|_| "ok"))
        .global_pipeline(hooks);
    let browser = Browser::new(app);
    browser
        .request(Method::POST, "/route?name=query")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("name=form")
        .send()
        .await
        .unwrap()
        .assert_body("route/query/form");
    browser
        .request(Method::POST, "/invalid")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
}
