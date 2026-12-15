use crate::{BindingError, ComponentConfiguration, Context, Nancy, StatusCode};
use serde_json::Value;
use std::{
    any::{Any, TypeId},
    collections::{BTreeMap, HashMap},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

pub use serde_json::Value as BindingValue;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingRegistrationError(pub String);
impl std::fmt::Display for BindingRegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for BindingRegistrationError {}
type Model = Arc<dyn Fn(&Context<'_>) -> Result<Box<dyn Any>, BindingError> + Send + Sync>;
type Body = Arc<dyn Fn(&Context<'_>) -> Result<Value, BindingError> + Send + Sync>;
type Converter = Arc<dyn Fn(&Context<'_>, Value) -> Result<Value, BindingError> + Send + Sync>;
type Naming = Arc<dyn Fn(&str) -> String + Send + Sync>;
#[derive(Clone, Default)]
struct Fields {
    aliases: HashMap<String, String>,
    naming: Option<Naming>,
    converters: BTreeMap<String, Converter>,
}
#[derive(Clone, Default)]
struct Registry {
    models: HashMap<TypeId, Model>,
    bodies: HashMap<String, Body>,
    fields: HashMap<TypeId, Fields>,
}
#[doc = include_str!("../docs/custom-binding.md")]
#[derive(Clone, Default)]
pub struct Bindings(Arc<Registry>);
impl ComponentConfiguration for Bindings {}
fn registration(message: &str) -> BindingRegistrationError {
    BindingRegistrationError(message.into())
}
fn component(name: &str) -> bool {
    !name.is_empty() && name.len() <= 1024 && !name.contains(['.', '[', ']', '*'])
}
fn checked<K: std::hash::Hash + Eq, V>(
    map: &mut HashMap<K, V>,
    key: K,
    value: V,
    replace: bool,
) -> Result<(), BindingRegistrationError> {
    if map.contains_key(&key) != replace {
        return Err(registration(if replace {
            "missing binding registration"
        } else {
            "duplicate binding registration"
        }));
    }
    map.insert(key, value);
    Ok(())
}
pub(crate) fn callback<T>(
    call: impl FnOnce() -> Result<T, BindingError>,
) -> Result<T, BindingError> {
    catch_unwind(AssertUnwindSafe(call))
        .unwrap_or_else(|_| Err(internal("binding_callback_panicked")))
}
pub(crate) fn internal(code: &'static str) -> BindingError {
    let mut error = BindingError::field("$", code);
    error.status = StatusCode::INTERNAL_SERVER_ERROR;
    error
}
impl Bindings {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn model<T: 'static>(
        self,
        binder: impl Fn(&Context<'_>) -> Result<T, BindingError> + Send + Sync + 'static,
    ) -> Result<Self, BindingRegistrationError> {
        self.register_model(binder, false)
    }
    pub fn replace_model<T: 'static>(
        self,
        binder: impl Fn(&Context<'_>) -> Result<T, BindingError> + Send + Sync + 'static,
    ) -> Result<Self, BindingRegistrationError> {
        self.register_model(binder, true)
    }
    fn register_model<T: 'static>(
        mut self,
        binder: impl Fn(&Context<'_>) -> Result<T, BindingError> + Send + Sync + 'static,
        replace: bool,
    ) -> Result<Self, BindingRegistrationError> {
        checked(
            &mut Arc::make_mut(&mut self.0).models,
            TypeId::of::<T>(),
            Arc::new(move |ctx| Ok(Box::new(binder(ctx)?))),
            replace,
        )?;
        Ok(self)
    }
    pub fn body(
        self,
        media: &str,
        deserializer: impl Fn(&Context<'_>) -> Result<Value, BindingError> + Send + Sync + 'static,
    ) -> Result<Self, BindingRegistrationError> {
        self.register_body(media, deserializer, false)
    }
    pub fn replace_body(
        self,
        media: &str,
        deserializer: impl Fn(&Context<'_>) -> Result<Value, BindingError> + Send + Sync + 'static,
    ) -> Result<Self, BindingRegistrationError> {
        self.register_body(media, deserializer, true)
    }
    fn register_body(
        mut self,
        media: &str,
        deserializer: impl Fn(&Context<'_>) -> Result<Value, BindingError> + Send + Sync + 'static,
        replace: bool,
    ) -> Result<Self, BindingRegistrationError> {
        let media = media.trim().to_ascii_lowercase();
        if !media
            .split_once('/')
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('/'))
            || !media.bytes().all(|b| b.is_ascii_graphic())
            || media.contains([';', ' ', '*', '"'])
        {
            return Err(registration("expected an exact media type"));
        }
        checked(
            &mut Arc::make_mut(&mut self.0).bodies,
            media,
            Arc::new(deserializer),
            replace,
        )?;
        Ok(self)
    }
    pub fn alias<T: 'static>(
        mut self,
        alias: &str,
        target: &str,
    ) -> Result<Self, BindingRegistrationError> {
        if !component(alias) || !component(target) {
            return Err(registration("expected simple field alias names"));
        }
        let fields = Arc::make_mut(&mut self.0)
            .fields
            .entry(TypeId::of::<T>())
            .or_default();
        checked(
            &mut fields.aliases,
            alias.to_ascii_lowercase(),
            target.into(),
            false,
        )?;
        Ok(self)
    }
    pub fn naming<T: 'static>(
        mut self,
        naming: impl Fn(&str) -> String + Send + Sync + 'static,
    ) -> Result<Self, BindingRegistrationError> {
        let fields = Arc::make_mut(&mut self.0)
            .fields
            .entry(TypeId::of::<T>())
            .or_default();
        if fields.naming.is_some() {
            return Err(registration("duplicate naming convention"));
        }
        fields.naming = Some(Arc::new(naming));
        Ok(self)
    }
    pub fn converter<T: 'static>(
        self,
        path: &str,
        converter: impl Fn(&Context<'_>, Value) -> Result<Value, BindingError> + Send + Sync + 'static,
    ) -> Result<Self, BindingRegistrationError> {
        self.register_converter::<T>(path, converter, false)
    }
    pub fn replace_converter<T: 'static>(
        self,
        path: &str,
        converter: impl Fn(&Context<'_>, Value) -> Result<Value, BindingError> + Send + Sync + 'static,
    ) -> Result<Self, BindingRegistrationError> {
        self.register_converter::<T>(path, converter, true)
    }
    fn register_converter<T: 'static>(
        mut self,
        path: &str,
        converter: impl Fn(&Context<'_>, Value) -> Result<Value, BindingError> + Send + Sync + 'static,
        replace: bool,
    ) -> Result<Self, BindingRegistrationError> {
        if path.is_empty() || path.len() > 1024 || path.split('.').any(str::is_empty) {
            return Err(registration("invalid converter path"));
        }
        let fields = Arc::make_mut(&mut self.0)
            .fields
            .entry(TypeId::of::<T>())
            .or_default();
        let path = path.to_ascii_lowercase();
        if fields.converters.contains_key(&path) != replace {
            return Err(registration("duplicate or missing converter"));
        }
        fields.converters.insert(path, Arc::new(converter));
        Ok(self)
    }
    pub(crate) fn current(ctx: &Context<'_>) -> Self {
        ctx.environment().get::<Self>().cloned().unwrap_or_default()
    }
    pub(crate) fn model_value<T: 'static>(
        &self,
        ctx: &Context<'_>,
    ) -> Option<Result<T, BindingError>> {
        let binder = self.0.models.get(&TypeId::of::<T>())?;
        Some(callback(|| binder(ctx)).and_then(|value| {
            value
                .downcast::<T>()
                .map(|v| *v)
                .map_err(|_| internal("model_binder_type_mismatch"))
        }))
    }
    pub(crate) fn handles_body(&self, media: &str) -> bool {
        self.0.bodies.contains_key(media)
    }
    pub(crate) fn body_value(
        &self,
        ctx: &Context<'_>,
        media: &str,
    ) -> Option<Result<Value, BindingError>> {
        let binder = self.0.bodies.get(media)?;
        Some((|| {
            if ctx.body().len() > crate::binding::configuration(ctx).max_body_bytes {
                let mut error = BindingError::field("$", "body_limit");
                error.status = StatusCode::PAYLOAD_TOO_LARGE;
                return Err(error);
            }
            let value = callback(|| binder(ctx))?;
            self.check(ctx, &value)?;
            Ok(value)
        })())
    }
    pub(crate) fn name<T: 'static>(&self, name: &str) -> Result<String, BindingError> {
        let Some(fields) = self.0.fields.get(&TypeId::of::<T>()) else {
            return Ok(name.into());
        };
        let name = callback(|| {
            Ok(fields
                .naming
                .as_ref()
                .map_or_else(|| name.into(), |f| f(name)))
        })?;
        let name = fields
            .aliases
            .get(&name.to_ascii_lowercase())
            .cloned()
            .unwrap_or(name);
        if !component(&name) {
            return Err(internal("invalid_mapped_field"));
        }
        Ok(name)
    }
    pub(crate) fn names<T: 'static>(
        &self,
        ctx: &Context<'_>,
        value: Value,
    ) -> Result<Value, BindingError> {
        if self
            .0
            .fields
            .get(&TypeId::of::<T>())
            .is_none_or(|f| f.aliases.is_empty() && f.naming.is_none())
        {
            return Ok(value);
        }
        self.check(ctx, &value)?;
        self.rename::<T>(value)
    }
    fn rename<T: 'static>(&self, value: Value) -> Result<Value, BindingError> {
        match value {
            Value::Object(map) => {
                let mut result = serde_json::Map::new();
                let mut seen = std::collections::HashSet::new();
                for (name, value) in map {
                    let name = self.name::<T>(&name)?;
                    if !seen.insert(name.to_ascii_lowercase()) {
                        return Err(BindingError::field(name, "duplicate_field"));
                    }
                    if result
                        .insert(name.clone(), self.rename::<T>(value)?)
                        .is_some()
                    {
                        return Err(BindingError::field(name, "duplicate_field"));
                    }
                }
                Ok(Value::Object(result))
            }
            Value::Array(values) => Ok(Value::Array(
                values
                    .into_iter()
                    .map(|v| self.rename::<T>(v))
                    .collect::<Result<_, _>>()?,
            )),
            value => Ok(value),
        }
    }
    pub(crate) fn convert<T: 'static>(
        &self,
        ctx: &Context<'_>,
        value: Value,
        path: &[String],
    ) -> Result<Value, BindingError> {
        let Some(fields) = self.0.fields.get(&TypeId::of::<T>()) else {
            return Ok(value);
        };
        if fields.converters.is_empty() {
            return Ok(value);
        }
        self.check(ctx, &value)?;
        let value = match value {
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(name, value)| {
                        let mut child = path.to_vec();
                        child.push(name.clone());
                        Ok((name, self.convert::<T>(ctx, value, &child)?))
                    })
                    .collect::<Result<_, BindingError>>()?,
            ),
            Value::Array(values) => Value::Array(
                values
                    .into_iter()
                    .enumerate()
                    .map(|(i, value)| {
                        let mut child = path.to_vec();
                        child.push(i.to_string());
                        self.convert::<T>(ctx, value, &child)
                    })
                    .collect::<Result<_, _>>()?,
            ),
            value => value,
        };
        let converter = fields
            .converters
            .iter()
            .filter(|(pattern, _)| path_match(pattern, path))
            .max_by(|(a, _), (b, _)| specificity(a).cmp(&specificity(b)).then_with(|| b.cmp(a)));
        if let Some((_, converter)) = converter {
            let location = if path.is_empty() {
                "$".into()
            } else {
                path.join(".")
            };
            let result = callback(|| converter(ctx, value)).map_err(|e| e.at(&location))?;
            self.check(ctx, &result)?;
            Ok(result)
        } else {
            Ok(value)
        }
    }
    fn check(&self, ctx: &Context<'_>, value: &Value) -> Result<(), BindingError> {
        let limits = crate::binding::configuration(ctx);
        let mut pending = vec![(value, 0)];
        let mut fields = 0usize;
        while let Some((value, depth)) = pending.pop() {
            if depth > limits.max_depth {
                return Err(BindingError::field("$", "depth_limit"));
            }
            match value {
                Value::Object(map) => {
                    fields += map.len();
                    pending.extend(map.values().map(|v| (v, depth + 1)));
                }
                Value::Array(values) => {
                    if values.len() > limits.max_collection {
                        return Err(BindingError::field("$", "collection_limit"));
                    }
                    pending.extend(values.iter().map(|v| (v, depth + 1)));
                }
                _ => {}
            }
            if fields > limits.max_fields {
                return Err(BindingError::field("$", "field_limit"));
            }
        }
        Ok(())
    }
}
fn path_match(pattern: &str, path: &[String]) -> bool {
    if pattern == "$" {
        return path.is_empty();
    }
    let parts: Vec<_> = pattern.split('.').collect();
    parts.len() == path.len()
        && parts
            .iter()
            .zip(path)
            .all(|(a, b)| *a == "*" || a.eq_ignore_ascii_case(b))
}
fn specificity(pattern: &str) -> usize {
    pattern.split('.').filter(|p| *p != "*").count()
}
impl Nancy {
    pub fn bindings(mut self, bindings: Bindings) -> Self {
        self.environment = Arc::new(self.environment.updated(bindings));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}
impl Context<'_> {
    pub fn bind_custom<T: 'static>(&self) -> Result<T, BindingError> {
        let _guard = crate::binding_guard::enter::<T>(self, 0)?;
        Bindings::current(self)
            .model_value::<T>(self)
            .unwrap_or_else(|| Err(internal("missing_model_binder")))
    }
}
