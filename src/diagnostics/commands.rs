use crate::{ConfigurationError, Context, RequestError, StatusCode};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{future::Future, pin::Pin, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticError {
    InvalidArguments,
    Failed,
}
impl std::fmt::Display for DiagnosticError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidArguments => "invalid diagnostic arguments",
            Self::Failed => "diagnostic command failed",
        })
    }
}
impl std::error::Error for DiagnosticError {}
impl DiagnosticError {
    pub(super) fn response(self) -> RequestError {
        match self {
            Self::InvalidArguments => {
                failure("invalid_diagnostic_arguments", StatusCode::BAD_REQUEST)
            }
            Self::Failed => failure(
                "diagnostic_command_failed",
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        }
    }
}
pub(super) fn failure(code: &str, status: StatusCode) -> RequestError {
    crate::security::request_error(code, status)
}
pub(super) fn label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
#[derive(Clone, Debug, Serialize)]
pub struct DiagnosticArgument {
    pub name: String,
    pub description: String,
    pub kind: DiagnosticArgumentKind,
}
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticArgumentKind {
    String,
    Number,
    Boolean,
    Object,
    Array,
}
#[derive(Clone, Debug, Serialize)]
pub struct DiagnosticCommandInfo {
    pub name: String,
    pub description: String,
    pub argument_type: String,
    pub arguments: Vec<DiagnosticArgument>,
    pub view: Option<String>,
}
type CommandFuture = Pin<Box<dyn Future<Output = Result<Value, DiagnosticError>> + Send>>;
type Command = Arc<dyn Fn(Value, Context<'static>) -> CommandFuture + Send + Sync>;
#[derive(Clone)]
pub struct DiagnosticCommand {
    pub(super) info: DiagnosticCommandInfo,
    execute: Command,
}
impl DiagnosticCommand {
    /// Argument deserialization and result serialization stay typed; there is no evaluator.
    pub fn new<A, R, F, Fut>(
        name: &str,
        description: &str,
        command: F,
    ) -> Result<Self, ConfigurationError>
    where
        A: DeserializeOwned + Send + 'static,
        R: Serialize + 'static,
        F: Fn(A, Context<'static>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<R, DiagnosticError>> + Send + 'static,
    {
        if !label(name) || description.is_empty() || description.len() > 256 {
            return Err(ConfigurationError(
                "invalid diagnostic command metadata".into(),
            ));
        }
        let command = Arc::new(command);
        Ok(Self {
            info: DiagnosticCommandInfo {
                name: name.into(),
                description: description.into(),
                argument_type: std::any::type_name::<A>().chars().take(256).collect(),
                arguments: vec![],
                view: None,
            },
            execute: Arc::new(move |value, ctx| {
                let command = command.clone();
                Box::pin(async move {
                    let arguments = serde_json::from_value::<A>(value)
                        .map_err(|_| DiagnosticError::InvalidArguments)?;
                    let result = command(arguments, ctx).await?;
                    let bytes = crate::output_limit::json(&result, 65536)
                        .map_err(|_| DiagnosticError::Failed)?;
                    let mut value =
                        serde_json::from_slice(&bytes).map_err(|_| DiagnosticError::Failed)?;
                    redact(&mut value, 0);
                    Ok(value)
                })
            }),
        })
    }
    pub fn argument(
        mut self,
        name: &str,
        description: &str,
        kind: DiagnosticArgumentKind,
    ) -> Result<Self, ConfigurationError> {
        if !label(name)
            || description.len() > 256
            || self.info.arguments.len() == 16
            || self.info.arguments.iter().any(|a| a.name == name)
        {
            return Err(ConfigurationError(
                "invalid diagnostic argument metadata".into(),
            ));
        }
        self.info.arguments.push(DiagnosticArgument {
            name: name.into(),
            description: description.into(),
            kind,
        });
        Ok(self)
    }
    /// Name an explicitly registered native template for the redacted result model.
    pub fn view(mut self, name: &str) -> Result<Self, ConfigurationError> {
        self.info.view = Some(
            crate::views::name(name)
                .map_err(|_| ConfigurationError("invalid diagnostic view".into()))?,
        );
        Ok(self)
    }
    pub fn information(&self) -> &DiagnosticCommandInfo {
        &self.info
    }
    pub(super) async fn invoke(
        &self,
        value: Value,
        ctx: Context<'static>,
    ) -> Result<Value, RequestError> {
        (self.execute)(value, ctx)
            .await
            .map_err(DiagnosticError::response)
    }
}
fn sensitive(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "key"
        || name.ends_with("_key")
        || [
            "password",
            "secret",
            "token",
            "authorization",
            "cookie",
            "credential",
        ]
        .iter()
        .any(|needle| name.contains(needle))
}
fn redact(value: &mut Value, depth: usize) {
    if depth == 16 {
        *value = Value::String("[truncated]".into());
        return;
    }
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                if sensitive(name) {
                    *value = Value::String("[redacted]".into());
                } else {
                    redact(value, depth + 1);
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                redact(value, depth + 1);
            }
        }
        _ => {}
    }
}
