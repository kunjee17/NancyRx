use nancyrx::{
    Browser, Constraint, ConstraintValue, Context, Decimal, Nancy, RouteDateTime, RouteVersion,
    StatusCode, Url, Uuid,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn builtins_have_positive_negative_and_boundary_cases() {
    let cases: &[(&str, &[&str], &[&str])] = &[
        (
            "int",
            &["-2147483648", "2147483647", "+42", " 7 "],
            &["2147483648", "-2147483649", "1.5", "banana"],
        ),
        (
            "long",
            &["-9223372036854775808", "9223372036854775807"],
            &["9223372036854775808", "1e3"],
        ),
        (
            "decimal",
            &["1,234.50", "-0.01", "10-", "79228162514264337593543950335"],
            &[
                "79228162514264337593543950336",
                "1e3",
                "1_000",
                "0.00000000000000000000000000001",
            ],
        ),
        (
            "guid",
            &[
                "67e55044-10b1-426f-9247-bb680e5fe0c8",
                "67e5504410b1426f9247bb680e5fe0c8",
                "{67e55044-10b1-426f-9247-bb680e5fe0c8}",
            ],
            &["not-guid", "67e55044-10b1-426f-9247-bb680e5fe0cz"],
        ),
        (
            "bool",
            &["true", "FALSE", " True "],
            &["1", "yes", "falsey"],
        ),
        ("alpha", &["Nancy", "雪", "café"], &["abc1", "a-b", "123"]),
        (
            "datetime",
            &["2024-02-29", "2024-02-29T12:30:45", "2024-02-29T12:30:45Z"],
            &["2023-02-29", "2024-13-01", "0000-01-01", "tomorrow"],
        ),
        (
            "datetime(yyyyMMdd)",
            &["20240229"],
            &["20230229", "2024-02-29"],
        ),
        ("datetime(%d-%m-%Y)", &["29-02-2024"], &["29-02-2023"]),
        ("min(2)", &["2", "3"], &["1", "2147483648"]),
        ("max(2)", &["1", "2"], &["3", "-2147483649"]),
        ("range(-2,2)", &["-2", "0", "2"], &["-3", "3"]),
        ("minlength(2)", &["ab", "😀"], &["a"]),
        ("maxlength(2)", &["a", "ab", "😀"], &["abc", "😀a"]),
        ("length(2)", &["a", "ab"], &["abc"]),
        ("length(2,3)", &["ab", "abc"], &["a", "abcd"]),
        (
            "version",
            &["1.2", "1.2.3", "1.2.3.4", "2147483647.0"],
            &["1", "1.2.3.4.5", "1.-2", "2147483648.0"],
        ),
    ];
    let url = Url::new("").unwrap();
    for (constraint, valid, invalid) in cases {
        let template = format!("/{{value:{constraint}}}");
        let browser = Browser::new(Nancy::new("/").get(&template, || "matched"));
        for (values, status) in [(*valid, StatusCode::OK), (*invalid, StatusCode::NOT_FOUND)] {
            for value in values {
                let path = url.route("/{value}", &[("value", value)]).unwrap();
                let result = browser.get(&path).send().await.unwrap();
                assert_eq!(
                    result.status, status,
                    "{constraint} accepted/rejected {value:?} incorrectly"
                );
            }
        }
    }
}

#[tokio::test]
async fn successful_constraints_expose_converted_types_and_original_text() {
    let browser = Browser::new(
        Nancy::new("/")
            .get("/int/{id:int}", |ctx: &Context| {
                assert_eq!(ctx.params.typed::<i32>("id"), Some(&42));
                assert_eq!(ctx.param("id"), Some("+42"));
                "int"
            })
            .get("/long/{id:long}", |ctx: &Context| {
                assert_eq!(ctx.params.typed::<i64>("id"), Some(&42));
                "long"
            })
            .get("/bool/{id:bool}", |ctx: &Context| {
                assert_eq!(ctx.params.typed::<bool>("id"), Some(&true));
                "bool"
            })
            .get("/decimal/{id:decimal}", |ctx: &Context| {
                assert_eq!(
                    ctx.params.typed::<Decimal>("id").unwrap().to_string(),
                    "1234.50"
                );
                "decimal"
            })
            .get("/guid/{id:guid}", |ctx: &Context| {
                assert!(ctx.params.typed::<Uuid>("id").is_some());
                "guid"
            })
            .get("/version/{id:version}", |ctx: &Context| {
                assert_eq!(ctx.params.typed::<RouteVersion>("id").unwrap().0, [1, 2, 3]);
                "version"
            })
            .get("/date/{id:datetime}", |ctx: &Context| {
                assert!(matches!(
                    ctx.params.typed::<RouteDateTime>("id"),
                    Some(RouteDateTime::Date(_))
                ));
                "date"
            }),
    );
    for (path, expected) in [
        ("/int/%2B42", "int"),
        ("/long/42", "long"),
        ("/bool/TRUE", "bool"),
        ("/decimal/1,234.50", "decimal"),
        ("/guid/67e55044-10b1-426f-9247-bb680e5fe0c8", "guid"),
        ("/version/1.2.3", "version"),
        ("/date/2024-02-29", "date"),
    ] {
        browser
            .get(path)
            .send()
            .await
            .unwrap()
            .assert_body(expected);
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Even(u32);
#[tokio::test]
async fn parameterized_custom_constraints_compile_once_select_and_propagate_values() {
    let compiles = Arc::new(AtomicUsize::new(0));
    let count = compiles.clone();
    let module = Nancy::new("/custom")
        .constraint("multiple", move |args| {
            count.fetch_add(1, Ordering::Relaxed);
            let divisor = args
                .first()
                .ok_or("divisor required")?
                .parse::<u32>()
                .map_err(|_| "bad divisor")?;
            if divisor == 0 {
                return Err("divisor must be nonzero".into());
            }
            Ok(Constraint::new(move |raw| {
                let n = raw.parse::<u32>().ok()?;
                (n % divisor == 0).then(|| ConstraintValue::new(raw, Even(n)))
            }))
        })
        .get("/{id:multiple(2)}", |ctx: &Context| {
            assert_eq!(ctx.params.typed::<Even>("id"), Some(&Even(4)));
            "even"
        })
        .get("/{id}", || "fallback");
    assert_eq!(compiles.load(Ordering::Relaxed), 1);
    let browser = Browser::new(Nancy::new("/").include(module));
    browser
        .get("/custom/4")
        .send()
        .await
        .unwrap()
        .assert_body("even");
    browser
        .get("/custom/3")
        .send()
        .await
        .unwrap()
        .assert_body("fallback");
    assert_eq!(compiles.load(Ordering::Relaxed), 1);
}

#[test]
fn invalid_constraint_names_arguments_and_ranges_fail_at_startup() {
    for spec in [
        "missing",
        "int(1)",
        "min()",
        "min(a)",
        "range(3,1)",
        "range(1)",
        "length(-1)",
        "length(2147483648)",
        "length(3,1)",
        "maxlength(1,2)",
        "datetime()",
        "datetime(bad)",
        "datetime(%Q)",
        "datetime(yyyyMMdd,extra)",
        "min((2))",
    ] {
        assert!(
            std::panic::catch_unwind(|| Nancy::new("/").get(&format!("/{{id:{spec}}}"), || "bad"))
                .is_err(),
            "accepted {spec}"
        );
    }
    assert!(
        std::panic::catch_unwind(
            || Nancy::new("/").constraint("int", |_| Ok(Constraint::new(|_| None)))
        )
        .is_err()
    );
}

#[tokio::test]
async fn constraint_names_ignore_case_and_replacing_text_removes_typed_values() {
    let browser = Browser::new(Nancy::new("/").get("/{id:INT}", |ctx: &Context| {
        assert_eq!(ctx.params.typed::<i32>("id"), Some(&42));
        let mut params = ctx.params.clone();
        params.insert("id", "replaced");
        assert!(params.typed::<i32>("id").is_none());
        "ok"
    }));
    browser.get("/42").send().await.unwrap().assert_body("ok");
}

#[tokio::test]
async fn composite_constraints_apply_and_plain_captures_remain_available() {
    let browser = Browser::new(
        Nancy::new("/").get("/{major:int}.{minor:int}", |ctx: &Context| {
            format!(
                "{}:{}",
                ctx.params.typed::<i32>("major").unwrap(),
                ctx.params.typed::<i32>("minor").unwrap()
            )
        }),
    );
    browser.get("/1.2").send().await.unwrap().assert_body("1:2");
    browser
        .get("/one.2")
        .send()
        .await
        .unwrap()
        .assert_status(StatusCode::NOT_FOUND);
}
