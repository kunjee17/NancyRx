use crate::{Context, Nancy, RouteConfiguration};
use std::{
    any::{Any, TypeId, type_name},
    collections::HashMap,
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigurationError(pub String);
impl std::fmt::Display for ConfigurationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ConfigurationError {}
pub trait ComponentConfiguration: Clone + Send + Sync + 'static {
    fn validate(&self) -> Result<(), ConfigurationError> {
        Ok(())
    }
}
type Validator = Arc<dyn Fn() -> Result<(), ConfigurationError> + Send + Sync>;
#[derive(Clone)]
struct Entry {
    name: &'static str,
    value: Arc<dyn Any + Send + Sync>,
    validate: Validator,
    overridden: bool,
    default_seen: bool,
}
#[doc = include_str!("../docs/environment.md")]
#[derive(Clone, Default)]
pub struct Environment {
    entries: HashMap<TypeId, Entry>,
}
impl Environment {
    /// Names of registered component types; configuration values are never reflected.
    pub fn component_names(&self) -> Vec<&'static str> {
        let mut names: Vec<_> = self.entries.values().map(|entry| entry.name).collect();
        names.sort_unstable();
        names
    }
    pub fn builder() -> EnvironmentBuilder {
        EnvironmentBuilder::default()
    }
    pub fn get<T: ComponentConfiguration>(&self) -> Option<&T> {
        self.entries.get(&TypeId::of::<T>())?.value.downcast_ref()
    }
    pub fn require<T: ComponentConfiguration>(&self) -> Result<&T, ConfigurationError> {
        self.get().ok_or_else(|| {
            ConfigurationError(format!("missing configuration: {}", type_name::<T>()))
        })
    }
    pub(crate) fn updated<T: ComponentConfiguration>(&self, value: T) -> Self {
        let mut env = self.clone();
        env.entries
            .insert(TypeId::of::<T>(), entry(value, true, false));
        env
    }
}
fn entry<T: ComponentConfiguration>(value: T, overridden: bool, default_seen: bool) -> Entry {
    let value = Arc::new(value);
    let check = value.clone();
    Entry {
        name: type_name::<T>(),
        value,
        validate: Arc::new(move || check.validate()),
        overridden,
        default_seen,
    }
}
pub struct EnvironmentBuilder {
    environment: Environment,
}
impl EnvironmentBuilder {
    pub fn empty() -> Self {
        Self {
            environment: Environment::default(),
        }
    }
    pub fn set<T: ComponentConfiguration>(mut self, value: T) -> Result<Self, ConfigurationError> {
        let id = TypeId::of::<T>();
        let previous = self.environment.entries.get(&id);
        if previous.is_some_and(|entry| entry.overridden) {
            return Err(ConfigurationError(format!(
                "duplicate override: {}",
                type_name::<T>()
            )));
        }
        let seen = previous.is_some_and(|entry| entry.default_seen);
        self.environment
            .entries
            .insert(id, entry(value, true, seen));
        Ok(self)
    }
    pub fn replace<T: ComponentConfiguration>(
        mut self,
        value: T,
    ) -> Result<Self, ConfigurationError> {
        let previous = self
            .environment
            .entries
            .get(&TypeId::of::<T>())
            .ok_or_else(|| {
                ConfigurationError(format!(
                    "cannot replace missing configuration: {}",
                    type_name::<T>()
                ))
            })?;
        self.environment
            .entries
            .insert(TypeId::of::<T>(), entry(value, true, previous.default_seen));
        Ok(self)
    }
    pub fn provide_default<T: ComponentConfiguration>(
        mut self,
        provider: impl FnOnce() -> T,
    ) -> Result<Self, ConfigurationError> {
        let id = TypeId::of::<T>();
        if let Some(existing) = self.environment.entries.get_mut(&id) {
            if existing.default_seen {
                return Err(ConfigurationError(format!(
                    "duplicate default provider: {}",
                    type_name::<T>()
                )));
            }
            existing.default_seen = true;
            return Ok(self);
        }
        self.environment
            .entries
            .insert(id, entry(provider(), false, true));
        Ok(self)
    }
    pub fn build(self) -> Result<Environment, ConfigurationError> {
        for value in self.environment.entries.values() {
            (value.validate)()?;
        }
        if self
            .environment
            .get::<TraceConfiguration>()
            .is_some_and(|config| config.enabled)
            && let Some(tracing) = self.environment.get::<crate::RequestTracing>()
        {
            tracing.set_enabled(true);
        }
        Ok(self.environment)
    }
}
impl Default for EnvironmentBuilder {
    fn default() -> Self {
        Self::empty()
            .provide_default(RouteConfiguration::default)
            .unwrap()
            .provide_default(crate::TransportConfiguration::default)
            .unwrap()
            .provide_default(crate::MultipartConfiguration::default)
            .unwrap()
            .provide_default(crate::Validators::default)
            .unwrap()
            .provide_default(crate::Bindings::default)
            .unwrap()
            .provide_default(crate::BindingConfiguration::default)
            .unwrap()
            .provide_default(JsonConfiguration::default)
            .unwrap()
            .provide_default(XmlConfiguration::default)
            .unwrap()
            .provide_default(ViewConfiguration::default)
            .unwrap()
            .provide_default(TraceConfiguration::default)
            .unwrap()
            .provide_default(crate::RequestTracing::default)
            .unwrap()
            .provide_default(DiagnosticsConfiguration::default)
            .unwrap()
    }
}
impl ComponentConfiguration for RouteConfiguration {
    fn validate(&self) -> Result<(), ConfigurationError> {
        crate::Url::new(&self.application_base)
            .map(|_| ())
            .map_err(|e| ConfigurationError(e.to_string()))
    }
}
#[doc = include_str!("../docs/json-binding.md")]
#[derive(Clone, Debug)]
pub struct JsonConfiguration {
    pub retain_casing: bool,
    pub serialize_enum_to_string: bool,
    pub exclude_null_values: bool,
    pub max_body_bytes: usize,
    pub max_depth: usize,
}
impl Default for JsonConfiguration {
    fn default() -> Self {
        Self {
            retain_casing: false,
            serialize_enum_to_string: false,
            exclude_null_values: false,
            max_body_bytes: 1024 * 1024,
            max_depth: 128,
        }
    }
}
impl ComponentConfiguration for JsonConfiguration {
    fn validate(&self) -> Result<(), ConfigurationError> {
        if self.max_depth > 128 {
            return Err(ConfigurationError("JSON depth must be at most 128".into()));
        }
        limits(self.max_body_bytes, self.max_depth)
    }
}
#[doc = include_str!("../docs/xml-binding.md")]
#[derive(Clone, Debug)]
pub struct XmlConfiguration {
    pub encoding_enabled: bool,
    pub max_body_bytes: usize,
    pub max_depth: usize,
}
impl Default for XmlConfiguration {
    fn default() -> Self {
        Self {
            encoding_enabled: false,
            max_body_bytes: 1024 * 1024,
            max_depth: 64,
        }
    }
}
impl ComponentConfiguration for XmlConfiguration {
    fn validate(&self) -> Result<(), ConfigurationError> {
        if self.max_depth > 128 {
            return Err(ConfigurationError("XML depth must be at most 128".into()));
        }
        limits(self.max_body_bytes, self.max_depth)
    }
}
fn limits(bytes: usize, depth: usize) -> Result<(), ConfigurationError> {
    if bytes == 0 || depth == 0 || depth > 1024 {
        Err(ConfigurationError(
            "body limit must be positive and depth must be 1..=1024".into(),
        ))
    } else {
        Ok(())
    }
}
#[derive(Clone, Debug, Default)]
pub struct ViewConfiguration {
    pub runtime_discovery: bool,
    pub runtime_updates: bool,
}
impl ComponentConfiguration for ViewConfiguration {}
#[derive(Clone, Debug, Default)]
pub struct TraceConfiguration {
    pub enabled: bool,
    pub display_error_traces: bool,
}
impl ComponentConfiguration for TraceConfiguration {}
#[derive(Clone, Debug)]
pub struct DiagnosticsConfiguration {
    pub enabled: bool,
    pub path: String,
    pub cookie_name: String,
    pub sliding_timeout_minutes: u32,
}
impl Default for DiagnosticsConfiguration {
    fn default() -> Self {
        Self {
            enabled: false,
            path: "/_Nancy".into(),
            cookie_name: "__ncd".into(),
            sliding_timeout_minutes: 15,
        }
    }
}
impl ComponentConfiguration for DiagnosticsConfiguration {
    fn validate(&self) -> Result<(), ConfigurationError> {
        if !self.path.starts_with('/')
            || self.path == "/"
            || self.path.starts_with("//")
            || self.path.contains(['?', '#'])
            || self.path.len() > 256
            || self.path.split('/').any(|part| part == "." || part == "..")
            || self
                .path
                .bytes()
                .any(|b| b.is_ascii_control() || b == b'\\' || b == b'%')
            || self
                .path
                .bytes()
                .any(|b| !b.is_ascii_alphanumeric() && !b"/._-".contains(&b))
            || self.path.split('/').skip(1).any(str::is_empty)
            || self.cookie_name.is_empty()
            || self.cookie_name.len() > 100
            || !self
                .cookie_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            || self.sliding_timeout_minutes == 0
            || self.sliding_timeout_minutes > 1440
        {
            Err(ConfigurationError(
                "invalid diagnostics configuration".into(),
            ))
        } else {
            Ok(())
        }
    }
}
impl Nancy {
    pub fn environment(mut self, environment: Environment) -> Result<Self, ConfigurationError> {
        let config = environment.require::<RouteConfiguration>()?.clone();
        self = self.routing_config(config);
        self.environment = Arc::new(environment.updated(self.configuration.as_ref().clone()));
        Ok(self)
    }
    pub fn configuration<T: ComponentConfiguration>(&self) -> Result<&T, ConfigurationError> {
        self.environment.require()
    }
}
impl Context<'_> {
    pub fn environment(&self) -> &Environment {
        &self.environment
    }
}
