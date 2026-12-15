use crate::{
    BindingError, ComponentConfiguration, Context, ErrorStage, IntoResponse, Nancy, RequestError,
    Response, StatusCode,
};
use serde::Serialize;
use std::{
    any::{Any, TypeId},
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ValidationError {
    pub field: String,
    pub code: String,
    pub message: String,
}
impl ValidationError {
    pub fn new(
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let field = field.into();
        Self {
            field: if field.is_empty() { "$".into() } else { field },
            code: code.into(),
            message: message.into(),
        }
    }
    pub fn model(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new("$", code, message)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ValidationResult {
    pub errors: Vec<ValidationError>,
    pub truncated: bool,
}
impl ValidationResult {
    pub fn new(errors: impl IntoIterator<Item = ValidationError>) -> Self {
        Self {
            errors: errors.into_iter().collect(),
            truncated: false,
        }
    }
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty() && !self.truncated
    }
    pub fn push(&mut self, error: ValidationError) {
        self.errors.push(error);
    }
    pub fn extend(&mut self, result: Self) {
        self.errors.extend(result.errors);
        self.truncated |= result.truncated;
    }
    pub fn errors_for(&self, field: &str) -> impl Iterator<Item = &ValidationError> {
        self.errors
            .iter()
            .filter(move |e| e.field.eq_ignore_ascii_case(field))
    }
    pub fn prefixed(mut self, prefix: &str) -> Self {
        if prefix.is_empty() || prefix == "$" {
            return self;
        }
        for error in &mut self.errors {
            error.field = if error.field == "$" {
                prefix.into()
            } else {
                format!("{prefix}.{}", error.field)
            };
        }
        self
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct ValidationFailure {
    #[serde(flatten)]
    pub result: ValidationResult,
    pub code: &'static str,
    #[serde(skip)]
    pub status: StatusCode,
}
impl ValidationFailure {
    pub fn invalid(result: ValidationResult) -> Self {
        Self {
            result,
            code: "validation_failed",
            status: StatusCode::UNPROCESSABLE_ENTITY,
        }
    }
    pub fn with_status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }
    pub(crate) fn internal(code: &'static str) -> Self {
        Self {
            result: ValidationResult::default(),
            code,
            status: StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
    pub(crate) fn public_response(&self) -> Response {
        json_response(self, self.status)
    }
}
impl std::fmt::Display for ValidationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code)
    }
}
impl std::error::Error for ValidationFailure {}
fn json_response(value: &impl Serialize, status: StatusCode) -> Response {
    let mut response = serde_json::to_vec(value)
        .expect("validation result serialization is infallible")
        .into_response();
    *response.status_mut() = status;
    response.headers_mut().insert(
        http::header::CONTENT_TYPE,
        "application/json".parse().unwrap(),
    );
    response
}
impl IntoResponse for ValidationFailure {
    fn into_response(self) -> Response {
        let mut response = crate::errors::generated(self.public_response());
        let mut error = RequestError::new(ErrorStage::Validation, self.code);
        error.status = self.status;
        response.extensions_mut().insert(error);
        response.extensions_mut().insert(self);
        response
    }
}
impl IntoResponse for ValidationResult {
    fn into_response(self) -> Response {
        if self.is_valid() {
            json_response(&self, StatusCode::OK)
        } else {
            ValidationFailure::invalid(self).into_response()
        }
    }
}
#[derive(Clone, Debug)]
pub enum ModelError {
    Binding(BindingError),
    Validation(ValidationFailure),
}
impl From<BindingError> for ModelError {
    fn from(error: BindingError) -> Self {
        Self::Binding(error)
    }
}
impl From<ValidationFailure> for ModelError {
    fn from(error: ValidationFailure) -> Self {
        Self::Validation(error)
    }
}
impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Binding(e) => e.fmt(f),
            Self::Validation(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for ModelError {}
impl IntoResponse for ModelError {
    fn into_response(self) -> Response {
        match self {
            Self::Binding(e) => e.into_response(),
            Self::Validation(e) => e.into_response(),
        }
    }
}

pub struct ValidationContext<'a> {
    pub request: &'a Context<'a>,
    pub locale: &'a str,
}
#[derive(Clone, Debug)]
pub struct ValidationLocale(pub String);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationRegistrationError(pub String);
impl std::fmt::Display for ValidationRegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ValidationRegistrationError {}
pub trait Validator<T>: Send + Sync {
    fn validate(&self, model: &T, context: &ValidationContext<'_>) -> ValidationResult;
    fn describe(&self) -> Vec<crate::RuleDescription> {
        Vec::new()
    }
    fn validate_configuration(&self) -> Result<(), ValidationRegistrationError> {
        Ok(())
    }
}
impl<T, F> Validator<T> for F
where
    F: Fn(&T, &ValidationContext<'_>) -> ValidationResult + Send + Sync,
{
    fn validate(&self, model: &T, context: &ValidationContext<'_>) -> ValidationResult {
        self(model, context)
    }
}
type Check = Arc<
    dyn Fn(&dyn Any, &ValidationContext<'_>) -> Result<ValidationResult, ValidationFailure>
        + Send
        + Sync,
>;
type Localizer = Arc<dyn Fn(&str, &ValidationError) -> Option<String> + Send + Sync>;
#[derive(Clone)]
struct Entry {
    name: String,
    descriptions: Vec<crate::RuleDescription>,
    check: Check,
}
#[doc = include_str!("../docs/validation.md")]
#[derive(Clone)]
pub struct Validators {
    entries: Arc<HashMap<TypeId, Vec<Entry>>>,
    localizer: Option<Localizer>,
    locale: String,
    allow_missing: bool,
    max_errors: usize,
}
impl Default for Validators {
    fn default() -> Self {
        Self {
            entries: Arc::new(HashMap::new()),
            localizer: None,
            locale: "en".into(),
            allow_missing: false,
            max_errors: 1024,
        }
    }
}
impl ComponentConfiguration for Validators {}
impl Validators {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register<T: 'static>(
        self,
        name: &str,
        validator: impl Validator<T> + 'static,
    ) -> Result<Self, ValidationRegistrationError> {
        self.install(name, validator, false)
    }
    pub fn replace<T: 'static>(
        self,
        name: &str,
        validator: impl Validator<T> + 'static,
    ) -> Result<Self, ValidationRegistrationError> {
        self.install(name, validator, true)
    }
    pub fn check<T: 'static>(
        self,
        name: &str,
        validator: impl Fn(&T, &ValidationContext<'_>) -> ValidationResult + Send + Sync + 'static,
    ) -> Result<Self, ValidationRegistrationError> {
        self.register(name, validator)
    }
    fn install<T: 'static>(
        mut self,
        name: &str,
        validator: impl Validator<T> + 'static,
        replace: bool,
    ) -> Result<Self, ValidationRegistrationError> {
        if name.trim().is_empty() {
            return Err(ValidationRegistrationError(
                "validator name cannot be empty".into(),
            ));
        }
        catch_unwind(AssertUnwindSafe(|| validator.validate_configuration())).map_err(|_| {
            ValidationRegistrationError("validator configuration panicked".into())
        })??;
        let entries = Arc::make_mut(&mut self.entries)
            .entry(TypeId::of::<T>())
            .or_default();
        let position = entries.iter().position(|entry| entry.name == name);
        if position.is_some() != replace {
            return Err(ValidationRegistrationError(
                "duplicate or missing validator name".into(),
            ));
        }
        let descriptions = catch_unwind(AssertUnwindSafe(|| validator.describe()))
            .map_err(|_| ValidationRegistrationError("validator description panicked".into()))?;
        let entry = Entry {
            name: name.into(),
            descriptions,
            check: Arc::new(move |value, ctx| {
                value
                    .downcast_ref::<T>()
                    .map(|value| validator.validate(value, ctx))
                    .ok_or_else(|| ValidationFailure::internal("validator_type_mismatch"))
            }),
        };
        if let Some(index) = position {
            entries[index] = entry;
        } else {
            entries.push(entry);
        }
        Ok(self)
    }
    pub fn describe<T: 'static>(&self) -> Vec<crate::RuleDescription> {
        self.entries
            .get(&TypeId::of::<T>())
            .into_iter()
            .flatten()
            .flat_map(|entry| entry.descriptions.iter().cloned())
            .collect()
    }
    pub fn allow_unregistered(mut self) -> Self {
        self.allow_missing = true;
        self
    }
    pub fn default_locale(
        mut self,
        locale: impl Into<String>,
    ) -> Result<Self, ValidationRegistrationError> {
        let locale = locale.into();
        if locale.is_empty() || locale.len() > 128 {
            return Err(ValidationRegistrationError(
                "invalid validation locale".into(),
            ));
        }
        self.locale = locale;
        Ok(self)
    }
    pub fn localize(
        mut self,
        localizer: impl Fn(&str, &ValidationError) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.localizer = Some(Arc::new(localizer));
        self
    }
    pub fn max_errors(mut self, maximum: usize) -> Result<Self, ValidationRegistrationError> {
        if maximum == 0 || maximum > 65536 {
            return Err(ValidationRegistrationError(
                "validation error limit must be 1..=65536".into(),
            ));
        }
        self.max_errors = maximum;
        Ok(self)
    }
    fn run<T: 'static>(
        &self,
        ctx: &Context<'_>,
        model: &T,
        locale: &str,
    ) -> Result<ValidationResult, ValidationFailure> {
        let Some(entries) = self.entries.get(&TypeId::of::<T>()) else {
            return if self.allow_missing {
                Ok(ValidationResult::default())
            } else {
                Err(ValidationFailure::internal("missing_validator"))
            };
        };
        let validation = ValidationContext {
            request: ctx,
            locale,
        };
        let mut result = ValidationResult::default();
        for (index, entry) in entries.iter().enumerate() {
            let next = catch_unwind(AssertUnwindSafe(|| (entry.check)(model, &validation)))
                .map_err(|_| ValidationFailure::internal("validator_panicked"))??;
            result.extend(next);
            if result.errors.len() > self.max_errors {
                result.errors.truncate(self.max_errors);
                result.truncated = true;
                break;
            }
            if result.errors.len() == self.max_errors && index + 1 < entries.len() {
                result.truncated = true;
                break;
            }
        }
        if let Some(localizer) = &self.localizer {
            for error in &mut result.errors {
                if let Some(message) =
                    catch_unwind(AssertUnwindSafe(|| localizer(locale, error)))
                        .map_err(|_| ValidationFailure::internal("validation_localizer_panicked"))?
                {
                    error.message = message;
                }
            }
        }
        Ok(result)
    }
}
impl Nancy {
    pub fn validators(mut self, validators: Validators) -> Self {
        self.environment = Arc::new(self.environment.updated(validators));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}
impl Context<'_> {
    pub fn validate<T: 'static>(&self, model: &T) -> Result<ValidationResult, ValidationFailure> {
        let validators = self
            .environment()
            .get::<Validators>()
            .cloned()
            .unwrap_or_default();
        let locale = self
            .extension::<ValidationLocale>()
            .map(|l| l.0)
            .unwrap_or_else(|| validators.locale.clone());
        self.validate_with_locale(model, &locale)
    }
    pub fn validate_with_locale<T: 'static>(
        &self,
        model: &T,
        locale: &str,
    ) -> Result<ValidationResult, ValidationFailure> {
        let _guard = crate::binding_guard::enter::<T>(self, 5)
            .map_err(|_| ValidationFailure::internal("cyclic_validation"))?;
        let validators = self
            .environment()
            .get::<Validators>()
            .cloned()
            .unwrap_or_default();
        let result = validators.run(self, model, locale);
        match &result {
            Ok(result) => {
                self.insert(result.clone());
            }
            Err(error) => {
                self.insert(error.clone());
            }
        }
        result
    }
    pub fn bind_validate<T: serde::de::DeserializeOwned + 'static>(&self) -> Result<T, ModelError> {
        let model = self.bind::<T>()?;
        let result = self.validate(&model)?;
        if !result.is_valid() {
            return Err(ValidationFailure::invalid(result).into());
        }
        Ok(model)
    }
}
