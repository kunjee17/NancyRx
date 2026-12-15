use crate::{BindingError, Context, FieldError, StatusCode};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollectionUpdate {
    #[default]
    MergeByIndex,
    Replace,
}
#[doc = include_str!("../docs/binding-policy.md")]
#[derive(Clone, Debug)]
pub struct BindingConfig {
    pub overwrite: bool,
    pub body_only: bool,
    pub ignore_errors: bool,
    pub excluded_fields: Vec<String>,
    pub allowed_fields: Option<Vec<String>>,
    pub collections: CollectionUpdate,
}
impl Default for BindingConfig {
    fn default() -> Self {
        Self {
            overwrite: true,
            body_only: false,
            ignore_errors: false,
            excluded_fields: Vec::new(),
            allowed_fields: None,
            collections: CollectionUpdate::MergeByIndex,
        }
    }
}
impl BindingConfig {
    pub fn no_overwrite() -> Self {
        Self {
            overwrite: false,
            ..Self::default()
        }
    }
    pub fn exclude(mut self, path: impl Into<String>) -> Self {
        self.excluded_fields.push(path.into());
        self
    }
    pub fn allow_only(mut self, paths: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed_fields = Some(paths.into_iter().map(Into::into).collect());
        self
    }
    pub(crate) fn permits(&self, path: &[String]) -> bool {
        if self
            .excluded_fields
            .iter()
            .any(|pattern| matches(pattern, path, false))
        {
            return false;
        }
        self.allowed_fields
            .as_ref()
            .is_none_or(|patterns| patterns.iter().any(|pattern| matches(pattern, path, true)))
    }
    fn validate(&self) -> Result<(), BindingError> {
        for path in self
            .excluded_fields
            .iter()
            .chain(self.allowed_fields.iter().flatten())
        {
            if path.is_empty() || path.len() > 1024 || path.split('.').any(str::is_empty) {
                return Err(internal("invalid_binding_configuration"));
            }
        }
        Ok(())
    }
}
fn matches(pattern: &str, path: &[String], ancestor: bool) -> bool {
    let parts: Vec<_> = pattern.split('.').collect();
    if !ancestor && parts.len() == 1 {
        return path
            .last()
            .is_some_and(|last| last.eq_ignore_ascii_case(parts[0]));
    }
    if !ancestor && parts.len() > path.len() {
        return false;
    }
    parts
        .iter()
        .zip(path)
        .all(|(a, b)| *a == "*" || a.eq_ignore_ascii_case(b))
        && (ancestor || parts.len() <= path.len())
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct BindingReport {
    pub changed_fields: Vec<String>,
    pub skipped_fields: Vec<String>,
    pub ignored_errors: Vec<FieldError>,
}
fn internal(code: &'static str) -> BindingError {
    let mut error = BindingError::field("$", code);
    error.status = StatusCode::INTERNAL_SERVER_ERROR;
    error
}
fn serialized<T: Serialize>(model: &T) -> Result<Value, BindingError> {
    serde_json::to_value(model).map_err(|_| internal("model_serialization_failed"))
}
pub(crate) fn filtered(value: Value, path: &[String], config: &BindingConfig) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter_map(|(name, value)| {
                    let mut child = path.to_vec();
                    child.push(name.clone());
                    config
                        .permits(&child)
                        .then(|| (name, filtered(value, &child, config)))
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(
            values
                .into_iter()
                .enumerate()
                .filter_map(|(index, value)| {
                    let mut child = path.to_vec();
                    child.push(index.to_string());
                    config
                        .permits(&child)
                        .then(|| filtered(value, &child, config))
                })
                .collect(),
        ),
        value => value,
    }
}
impl Context<'_> {
    pub fn bind_with<T>(&self, config: BindingConfig) -> Result<(T, BindingReport), BindingError>
    where
        T: Serialize + DeserializeOwned + Default + PartialEq + 'static,
    {
        let mut model = T::default();
        let report = self.bind_to(&mut model, config)?;
        Ok((model, report))
    }
    pub fn bind_to<T>(
        &self,
        model: &mut T,
        config: BindingConfig,
    ) -> Result<BindingReport, BindingError>
    where
        T: Serialize + DeserializeOwned + Default + PartialEq + 'static,
    {
        let _guard = crate::binding_guard::enter::<T>(self, 4)?;
        let result = update(self, model, &config);
        match &result {
            Ok(report) => {
                self.insert(report.clone());
            }
            Err(error) => {
                self.insert(error.clone());
            }
        }
        result
    }
}
fn update<T>(
    ctx: &Context<'_>,
    model: &mut T,
    config: &BindingConfig,
) -> Result<BindingReport, BindingError>
where
    T: Serialize + DeserializeOwned + Default + PartialEq + 'static,
{
    config.validate()?;
    let mut report = BindingReport::default();
    if config.body_only && ctx.body().is_empty() {
        return Ok(report);
    }
    let original = serialized(model)?;
    let roundtrip: T = crate::binding::deserialize(original.clone(), ctx)
        .map_err(|_| internal("non_roundtrip_model"))?;
    if roundtrip != *model {
        return Err(internal("non_roundtrip_model"));
    }
    let defaults = serialized(&T::default())?;
    let (input, xml) = match crate::binding::input::<T>(ctx, config.body_only) {
        Ok(input) => input,
        Err(error) if config.ignore_errors && ignorable_parse(&error) => {
            report.ignored_errors.extend(error.fields);
            (
                if config.body_only {
                    Value::Object(Default::default())
                } else {
                    crate::binding::non_body_fields::<T>(ctx)?
                },
                false,
            )
        }
        Err(error) => return Err(error),
    };
    let bindings = crate::Bindings::current(ctx);
    let convert = |path: &[String], value: Value| bindings.convert::<T>(ctx, value, path);
    let mut plan = crate::binding_updates::Plan::new(
        config,
        &mut report,
        crate::binding::configuration(ctx),
        &convert,
    );
    plan.visit(&original, &input, Some(&defaults), Vec::new());
    let operations = plan.finish()?;
    let mut candidate = original.clone();
    for operation in &operations {
        operation.apply(&mut candidate)?;
    }
    match crate::binding::deserialize_mode::<T>(candidate, ctx, xml) {
        Ok(value) => {
            report.changed_fields = changed(&original, &serialized(&value)?, &operations);
            *model = value;
            Ok(report)
        }
        Err(error) if !config.ignore_errors => Err(error),
        Err(_) => partial(ctx, model, original, operations, xml, report),
    }
}
fn ignorable_parse(error: &BindingError) -> bool {
    error.status == StatusCode::BAD_REQUEST
        && error
            .fields
            .iter()
            .all(|e| matches!(e.code, "invalid_json" | "invalid_xml" | "empty_body"))
}
fn changed(
    before: &Value,
    after: &Value,
    operations: &[crate::binding_updates::Operation],
) -> Vec<String> {
    operations
        .iter()
        .filter(|op| op.get(before) != op.get(after))
        .map(|op| op.name())
        .collect()
}
fn partial<T>(
    ctx: &Context<'_>,
    model: &mut T,
    mut accepted: Value,
    operations: Vec<crate::binding_updates::Operation>,
    xml: bool,
    mut report: BindingReport,
) -> Result<BindingReport, BindingError>
where
    T: Serialize + DeserializeOwned,
{
    let mut latest = None;
    for operation in operations {
        let mut candidate = accepted.clone();
        if let Err(error) = operation.apply(&mut candidate) {
            report.ignored_errors.extend(error.fields);
            continue;
        }
        match crate::binding::deserialize_mode::<T>(candidate, ctx, xml) {
            Ok(value) => {
                let normalized = serialized(&value)?;
                if operation.get(&accepted) != operation.get(&normalized) {
                    report.changed_fields.push(operation.name());
                }
                accepted = normalized;
                latest = Some(value);
            }
            Err(error) => report.ignored_errors.extend(error.fields),
        }
    }
    if let Some(value) = latest {
        *model = value;
    }
    Ok(report)
}
