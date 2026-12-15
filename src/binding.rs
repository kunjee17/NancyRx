use crate::{
    ComponentConfiguration, ConfigurationError, Context, ErrorStage, IntoResponse, ParameterValue,
    Parameters, RequestError, Response, StatusCode,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FieldError {
    pub field: String,
    pub code: &'static str,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BindingError {
    pub fields: Vec<FieldError>,
    #[serde(skip)]
    pub status: StatusCode,
}
impl BindingError {
    pub fn field(field: impl Into<String>, code: &'static str) -> Self {
        Self {
            fields: vec![FieldError {
                field: field.into(),
                code,
            }],
            status: StatusCode::BAD_REQUEST,
        }
    }
    pub(crate) fn at(mut self, path: &str) -> Self {
        for error in &mut self.fields {
            if error.field == "$" {
                error.field = path.into();
            } else if path != "$"
                && error.field != path
                && !error.field.starts_with(&format!("{path}."))
            {
                error.field = format!("{path}.{}", error.field);
            }
        }
        self
    }
    pub(crate) fn public_response(&self) -> Response {
        let mut response = serde_json::to_vec(self)
            .expect("binding error serialization is infallible")
            .into_response();
        *response.status_mut() = self.status;
        response.headers_mut().insert(
            http::header::CONTENT_TYPE,
            "application/json".parse().unwrap(),
        );
        crate::errors::generated(response)
    }
}
impl std::fmt::Display for BindingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "binding failed at {}",
            self.fields.first().map(|e| e.field.as_str()).unwrap_or("$")
        )
    }
}
impl std::error::Error for BindingError {}
impl serde::de::Error for BindingError {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Self::field("$", "invalid_value")
    }
    fn missing_field(field: &'static str) -> Self {
        Self::field(field, "required")
    }
    fn duplicate_field(field: &'static str) -> Self {
        Self::field(field, "duplicate")
    }
}
impl IntoResponse for BindingError {
    fn into_response(self) -> Response {
        let mut response = self.public_response();
        let mut error = RequestError::new(ErrorStage::Binding, "model binding failed");
        error.status = self.status;
        response.extensions_mut().insert(error);
        response.extensions_mut().insert(self);
        response
    }
}
#[derive(Clone, Debug)]
pub struct BindingConfiguration {
    pub max_body_bytes: usize,
    pub max_fields: usize,
    pub max_depth: usize,
    pub max_collection: usize,
}
impl Default for BindingConfiguration {
    fn default() -> Self {
        Self {
            max_body_bytes: 1024 * 1024,
            max_fields: 1024,
            max_depth: 32,
            max_collection: 1024,
        }
    }
}
impl ComponentConfiguration for BindingConfiguration {
    fn validate(&self) -> Result<(), ConfigurationError> {
        if self.max_body_bytes == 0
            || self.max_fields == 0
            || self.max_depth == 0
            || self.max_depth > 64
            || self.max_collection == 0
            || self.max_collection > 65536
        {
            Err(ConfigurationError("invalid binding limits".into()))
        } else {
            Ok(())
        }
    }
}
pub(crate) fn configuration(ctx: &Context<'_>) -> BindingConfiguration {
    ctx.environment()
        .get::<BindingConfiguration>()
        .cloned()
        .unwrap_or_default()
}
pub(crate) fn media_type(ctx: &Context<'_>) -> Result<Option<String>, BindingError> {
    let Some(value) = ctx.headers().get(http::header::CONTENT_TYPE) else {
        return Ok(None);
    };
    let value = value
        .to_str()
        .map_err(|_| BindingError::field("$", "invalid_content_type"))?;
    let mut parts = value.split(';');
    let media = parts.next().unwrap().trim().to_ascii_lowercase();
    for parameter in parts {
        if let Some((name, value)) = parameter.trim().split_once('=')
            && name.eq_ignore_ascii_case("charset")
            && !value.trim().trim_matches('"').eq_ignore_ascii_case("utf-8")
        {
            return Err(BindingError::field("$", "unsupported_charset"));
        }
    }
    Ok(Some(media))
}
pub(crate) fn form(ctx: &Context<'_>) -> Result<Parameters, BindingError> {
    if ctx.body().len() > configuration(ctx).max_body_bytes {
        let mut error = BindingError::field("$", "body_limit");
        error.status = StatusCode::PAYLOAD_TOO_LARGE;
        return Err(error);
    }
    let text =
        std::str::from_utf8(ctx.body()).map_err(|_| BindingError::field("$", "invalid_utf8"))?;
    // Decode pairs independently to identify a bad field without echoing values.
    let mut params = Parameters::default();
    for (index, pair) in text.split('&').filter(|p| !p.is_empty()).enumerate() {
        if index >= configuration(ctx).max_fields {
            return Err(BindingError::field("$", "field_limit"));
        }
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = crate::context::decode_component(&name.replace('+', " "))
            .map_err(|_| BindingError::field("$", "invalid_encoding"))?;
        let value = crate::context::decode_component(&value.replace('+', " "))
            .map_err(|_| BindingError::field(&name, "invalid_encoding"))?;
        params.append(name, value);
    }
    Ok(params)
}
fn path(
    name: &str,
    limits: &BindingConfiguration,
    map: &dyn Fn(&str) -> Result<String, BindingError>,
) -> Result<Vec<String>, BindingError> {
    if name.is_empty() || name.len() > 1024 {
        return Err(BindingError::field("$", "invalid_field"));
    }
    let name = name.strip_suffix("[]").unwrap_or(name);
    let mut result = Vec::new();
    for segment in name.split('.') {
        static SEGMENT: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"^[^\[\]]+(?:\[[^\[\]]+\])*$").unwrap());
        if !SEGMENT.is_match(segment) {
            return Err(BindingError::field(name, "invalid_field"));
        }
        let normalized = segment.replace('[', ".").replace(']', "");
        for part in normalized.split('.') {
            let (base, index) = part
                .rsplit_once('_')
                .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                .map(|(a, b)| (a, Some(b)))
                .unwrap_or((part, None));
            if base.is_empty() {
                return Err(BindingError::field(name, "invalid_field"));
            }
            let mapped = if base.bytes().all(|b| b.is_ascii_digit()) {
                base.into()
            } else {
                map(base)?
            };
            result.push(canonical(&mapped)?);
            if let Some(index) = index {
                result.push(canonical(index)?);
            }
        }
    }
    if result.len() > limits.max_depth {
        return Err(BindingError::field(name, "depth_limit"));
    }
    Ok(result)
}
fn canonical(part: &str) -> Result<String, BindingError> {
    if part.bytes().all(|b| b.is_ascii_digit()) {
        return part
            .parse::<u16>()
            .map(|n| n.to_string())
            .map_err(|_| BindingError::field("$", "index_limit"));
    }
    Ok(part.to_ascii_lowercase())
}
fn insert(root: &mut Value, path: &[String], value: Value) -> Result<(), BindingError> {
    let (first, rest) = path
        .split_first()
        .ok_or_else(|| BindingError::field("$", "invalid_field"))?;
    let map = root
        .as_object_mut()
        .ok_or_else(|| BindingError::field(path.join("."), "conflicting_shape"))?;
    if rest.is_empty() {
        if map.contains_key(first) {
            return Err(BindingError::field(path.join("."), "conflicting_shape"));
        }
        map.insert(first.clone(), value);
        return Ok(());
    }
    insert(
        map.entry(first.clone())
            .or_insert_with(|| Value::Object(Map::new())),
        rest,
        value,
    )
    .map_err(|error| error.at(first))
}
pub(crate) fn fields_mapped(
    ctx: &Context<'_>,
    sources: &[&Parameters],
    map: &dyn Fn(&str) -> Result<String, BindingError>,
) -> Result<Value, BindingError> {
    let limits = configuration(ctx);
    let mut entries = BTreeMap::new();
    let mut count = 0usize;
    for source in sources {
        let mut seen = std::collections::HashSet::new();
        for (name, values) in source.iter() {
            count += values.len();
            if count > limits.max_fields {
                return Err(BindingError::field("$", "field_limit"));
            }
            let path = path(name, &limits, map)?;
            if !seen.insert(path.clone()) {
                return Err(BindingError::field(path.join("."), "duplicate_field"));
            }
            entries.entry(path).or_insert_with(|| {
                values
                    .iter()
                    .map(|v| match v {
                        ParameterValue::Null => Value::Null,
                        ParameterValue::Text(v) => Value::String(v.clone()),
                    })
                    .collect::<Vec<_>>()
            });
        }
    }
    let mut root = Value::Object(Map::new());
    for (path, mut values) in entries {
        if values.len() > limits.max_collection {
            return Err(BindingError::field(path.join("."), "collection_limit"));
        }
        let value = if values.len() == 1 {
            values.pop().unwrap()
        } else {
            Value::Array(values)
        };
        insert(&mut root, &path, value)?;
    }
    Ok(root)
}
pub(crate) fn deserialize<T: DeserializeOwned>(
    value: Value,
    ctx: &Context<'_>,
) -> Result<T, BindingError> {
    T::deserialize(crate::form_deserializer::Deserializer {
        value,
        path: "$".into(),
        limit: configuration(ctx).max_collection,
        xml: false,
    })
}
pub(crate) fn deserialize_mode<T: DeserializeOwned>(
    value: Value,
    ctx: &Context<'_>,
    xml: bool,
) -> Result<T, BindingError> {
    T::deserialize(crate::form_deserializer::Deserializer {
        value,
        path: "$".into(),
        limit: configuration(ctx).max_collection,
        xml,
    })
}
fn route_fields(ctx: &Context<'_>) -> Parameters {
    let mut route = Parameters::default();
    for (name, values) in ctx.params.iter() {
        for value in values {
            if let ParameterValue::Text(value) = value {
                route.append(name, value.clone());
            }
        }
    }
    route
}
pub(crate) fn non_body_fields<T: 'static>(ctx: &Context<'_>) -> Result<Value, BindingError> {
    let bindings = crate::Bindings::current(ctx);
    fields_mapped(ctx, &[&ctx.query, &route_fields(ctx)], &|name| {
        bindings.name::<T>(name)
    })
}
pub(crate) fn input<T: 'static>(
    ctx: &Context<'_>,
    body_only: bool,
) -> Result<(Value, bool), BindingError> {
    let media = media_type(ctx)?;
    let bindings = crate::Bindings::current(ctx);
    let mapped =
        |sources: &[&Parameters]| fields_mapped(ctx, sources, &|name| bindings.name::<T>(name));
    let route = route_fields(ctx);
    let sources = if body_only {
        Vec::new()
    } else {
        vec![&ctx.query, &route]
    };
    if let Some(result) = media
        .as_deref()
        .and_then(|media| bindings.body_value(ctx, media))
    {
        let mut value = bindings.names::<T>(ctx, result?)?;
        crate::json_binding::overlay(&mut value, mapped(&sources)?);
        return Ok((value, false));
    }
    if crate::multipart::supports(ctx) {
        let form = crate::multipart::fields(ctx)?;
        let mut sources = sources;
        sources.insert(0, &form);
        return Ok((mapped(&sources)?, false));
    }
    let xml = media.as_deref().is_some_and(crate::xml_binding::supports);
    let json = media.as_deref().is_some_and(crate::json_binding::supports);
    if xml || json {
        let mut value = if xml {
            crate::xml_binding::body(ctx)?
        } else {
            crate::json_binding::body(ctx)?
        };
        value = bindings.names::<T>(ctx, value)?;
        crate::json_binding::overlay(&mut value, mapped(&sources)?);
        return Ok((value, xml));
    }
    if !ctx.body().is_empty() && media.as_deref() != Some("application/x-www-form-urlencoded") {
        let mut error = BindingError::field("$", "unsupported_media_type");
        error.status = StatusCode::UNSUPPORTED_MEDIA_TYPE;
        return Err(error);
    }
    let form = form(ctx)?;
    let mut sources = sources;
    sources.insert(0, &form);
    Ok((mapped(&sources)?, false))
}
impl Context<'_> {
    #[doc = include_str!("../docs/binding.md")]
    pub fn bind<T: DeserializeOwned + 'static>(&self) -> Result<T, BindingError> {
        let result = (|| {
            let _guard = crate::binding_guard::enter::<T>(self, 0)?;
            let bindings = crate::Bindings::current(self);
            if let Some(result) = bindings.model_value::<T>(self) {
                return result;
            }
            let (value, xml) = input::<T>(self, false)?;
            deserialize_mode(bindings.convert::<T>(self, value, &[])?, self, xml)
        })();
        if let Err(error) = &result {
            self.insert(error.clone());
        }
        result
    }
    pub fn bind_query<T: DeserializeOwned + 'static>(&self) -> Result<T, BindingError> {
        source::<T>(self, &self.query, 1)
    }
    pub fn bind_route<T: DeserializeOwned + 'static>(&self) -> Result<T, BindingError> {
        source::<T>(self, &self.params, 2)
    }
    pub fn bind_form<T: DeserializeOwned + 'static>(&self) -> Result<T, BindingError> {
        source::<T>(self, &form(self)?, 3)
    }
}

fn source<T: DeserializeOwned + 'static>(
    ctx: &Context<'_>,
    source: &Parameters,
    kind: u8,
) -> Result<T, BindingError> {
    let _guard = crate::binding_guard::enter::<T>(ctx, kind)?;
    let bindings = crate::Bindings::current(ctx);
    let value = fields_mapped(ctx, &[source], &|name| bindings.name::<T>(name))?;
    deserialize(bindings.convert::<T>(ctx, value, &[])?, ctx)
}
