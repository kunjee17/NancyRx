use nancyrx::{ModuleCatalog, Nancy};

/// A reusable extension exported by a separately compiled dependency crate.
pub fn install(catalog: ModuleCatalog) -> ModuleCatalog {
    catalog.register("external.health", || {
        Nancy::new("/shared").get("/health", || "external ready")
    })
}

#[derive(Debug, PartialEq)]
pub struct ExternalIdentity(pub String);
#[derive(Clone)]
pub struct ExternalBindingState(pub u32);
#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExternalPayload {
    pub name: String,
    pub count: u32,
}

pub fn install_validators(
    validators: nancyrx::Validators,
) -> Result<nancyrx::Validators, nancyrx::ValidationRegistrationError> {
    use nancyrx::{Rules, TextRule};
    validators.register(
        "external.payload",
        Rules::<ExternalPayload>::new()
            .text_field(
                "name",
                |p| &p.name,
                [TextRule::Required, TextRule::Length { min: 2, max: 20 }],
            )?
            .range("count", |p| p.count, 1, 100)?
            .message("name", "required", "External name is required"),
    )
}

pub fn install_bindings(
    bindings: nancyrx::Bindings,
) -> Result<nancyrx::Bindings, nancyrx::BindingRegistrationError> {
    use nancyrx::{BindingError, BindingValue};
    bindings
        .model::<ExternalIdentity>(|ctx| {
            let state = ctx
                .extension::<ExternalBindingState>()
                .ok_or_else(|| BindingError::field("$", "missing_state"))?;
            ctx.insert(ExternalBindingState(state.0 + 1));
            Ok(ExternalIdentity(
                ctx.header("x-identity").unwrap_or("anonymous").into(),
            ))
        })?
        .body("application/x-external", |ctx| {
            let state = ctx
                .extension::<ExternalBindingState>()
                .ok_or_else(|| BindingError::field("$", "missing_state"))?;
            ctx.insert(ExternalBindingState(state.0 + 1));
            let text = std::str::from_utf8(ctx.body())
                .map_err(|_| BindingError::field("$", "invalid_utf8"))?;
            let (name, count) = text
                .split_once('|')
                .ok_or_else(|| BindingError::field("$", "invalid_external_payload"))?;
            Ok(BindingValue::Object(
                [
                    ("displayName".into(), BindingValue::String(name.into())),
                    ("count".into(), BindingValue::String(count.into())),
                ]
                .into_iter()
                .collect(),
            ))
        })?
        .alias::<ExternalPayload>("displayName", "name")?
        .converter::<ExternalPayload>("count", |ctx, value| {
            assert!(ctx.extension::<ExternalBindingState>().is_some());
            let count = value
                .as_str()
                .and_then(|s| s.strip_suffix(" widgets"))
                .and_then(|s| s.parse::<u32>().ok())
                .ok_or_else(|| BindingError::field("$", "invalid_widget_count"))?;
            Ok(BindingValue::Number(count.into()))
        })
}
