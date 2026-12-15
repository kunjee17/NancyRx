use crate::{ComponentConfiguration, Context, Nancy, RequestError, Response};
use serde::Serialize;
use serde_json::Value;
use std::{
    any::{Any, TypeId},
    collections::HashMap,
    sync::Arc,
};
type Converter = Arc<dyn Fn(&Context<'_>, &dyn Any) -> Result<Value, RequestError> + Send + Sync>;
type Serializer = Arc<dyn Fn(&Context<'_>, &Value) -> Result<Vec<u8>, RequestError> + Send + Sync>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepresentationError(pub String);
impl std::fmt::Display for RepresentationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for RepresentationError {}
#[derive(Clone, Default)]
pub struct Serializers {
    converters: Arc<HashMap<TypeId, Converter>>,
    serializers: Arc<HashMap<String, Serializer>>,
}
impl ComponentConfiguration for Serializers {}
pub(crate) fn media(value: &str) -> Result<String, RepresentationError> {
    let value = value.trim().to_ascii_lowercase();
    let token = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-*".contains(&b))
    };
    match value.split_once('/') {
        Some((a, b)) if token(a) && token(b) => Ok(value),
        _ => Err(RepresentationError("invalid media type".into())),
    }
}
impl Serializers {
    pub(crate) fn media_types(&self) -> Vec<String> {
        self.serializers.keys().cloned().collect()
    }
    pub(crate) fn supports(&self, media: &str) -> bool {
        self.serializers.contains_key(media)
            || media == "application/json"
            || media == "application/xml"
            || media == "text/xml"
            || media.ends_with("+json")
            || media.ends_with("+xml")
    }
    pub fn new() -> Self {
        Self::default()
    }
    pub(crate) fn current(ctx: &Context<'_>) -> Self {
        ctx.environment().get::<Self>().cloned().unwrap_or_default()
    }
    pub fn converter<T: 'static>(
        self,
        callback: impl Fn(&Context<'_>, &T) -> Result<Value, RequestError> + Send + Sync + 'static,
    ) -> Result<Self, RepresentationError> {
        self.install_converter(callback, false)
    }
    pub fn replace_converter<T: 'static>(
        self,
        callback: impl Fn(&Context<'_>, &T) -> Result<Value, RequestError> + Send + Sync + 'static,
    ) -> Result<Self, RepresentationError> {
        self.install_converter(callback, true)
    }
    fn install_converter<T: 'static>(
        mut self,
        callback: impl Fn(&Context<'_>, &T) -> Result<Value, RequestError> + Send + Sync + 'static,
        replace: bool,
    ) -> Result<Self, RepresentationError> {
        let key = TypeId::of::<T>();
        if self.converters.contains_key(&key) != replace {
            return Err(RepresentationError(
                "duplicate or missing representation converter".into(),
            ));
        }
        Arc::make_mut(&mut self.converters).insert(
            key,
            Arc::new(move |ctx, value| {
                callback(
                    ctx,
                    value
                        .downcast_ref()
                        .ok_or_else(|| crate::formatters::failure("converter_type_mismatch"))?,
                )
            }),
        );
        Ok(self)
    }
    pub fn serializer(
        self,
        content_type: &str,
        callback: impl Fn(&Context<'_>, &Value) -> Result<Vec<u8>, RequestError> + Send + Sync + 'static,
    ) -> Result<Self, RepresentationError> {
        self.install_serializer(content_type, callback, false)
    }
    pub fn replace_serializer(
        self,
        content_type: &str,
        callback: impl Fn(&Context<'_>, &Value) -> Result<Vec<u8>, RequestError> + Send + Sync + 'static,
    ) -> Result<Self, RepresentationError> {
        self.install_serializer(content_type, callback, true)
    }
    fn install_serializer(
        mut self,
        content_type: &str,
        callback: impl Fn(&Context<'_>, &Value) -> Result<Vec<u8>, RequestError> + Send + Sync + 'static,
        replace: bool,
    ) -> Result<Self, RepresentationError> {
        let key = media(content_type)?;
        let exists = self.serializers.contains_key(&key)
            || ["application/json", "application/xml"].contains(&key.as_str());
        if exists != replace {
            return Err(RepresentationError(
                "duplicate or missing serializer".into(),
            ));
        }
        Arc::make_mut(&mut self.serializers).insert(key, Arc::new(callback));
        Ok(self)
    }
    pub fn render<T: Serialize + 'static>(
        &self,
        ctx: &Context<'_>,
        value: &T,
        content_type: &str,
    ) -> Result<Response, RequestError> {
        let _guard = crate::binding_guard::enter::<T>(ctx, 6)
            .map_err(|_| crate::formatters::failure("cyclic_serialization"))?;
        crate::pipeline::protected(crate::ErrorStage::Rendering, || {
            let value = self.value(ctx, value)?;
            self.render_value(ctx, &value, content_type)
        })
    }
    pub fn value<T: Serialize + 'static>(
        &self,
        ctx: &Context<'_>,
        value: &T,
    ) -> Result<Value, RequestError> {
        let _guard = crate::binding_guard::enter::<T>(ctx, 7)
            .map_err(|_| crate::formatters::failure("cyclic_serialization"))?;
        crate::pipeline::protected(crate::ErrorStage::Rendering, || {
            match self.converters.get(&TypeId::of::<T>()) {
                Some(converter) => converter(ctx, value),
                None => serde_json::to_value(value)
                    .map_err(|_| crate::formatters::failure("serialization_failed")),
            }
        })
    }
    fn render_value(
        &self,
        ctx: &Context<'_>,
        value: &Value,
        content_type: &str,
    ) -> Result<Response, RequestError> {
        let key = media(content_type)
            .map_err(|_| crate::formatters::failure("invalid_response_media"))?;
        let bytes = if let Some(serializer) = self.serializers.get(&key) {
            serializer(ctx, value)?
        } else if key == "application/json" || key.ends_with("+json") {
            serde_json::to_vec(value)
                .map_err(|_| crate::formatters::failure("serialization_failed"))?
        } else if key == "application/xml" || key == "text/xml" || key.ends_with("+xml") {
            quick_xml::se::to_string_with_root("model", value)
                .map_err(|_| crate::formatters::failure("serialization_failed"))?
                .into_bytes()
        } else {
            return Err(crate::formatters::failure("missing_serializer"));
        };
        let mut response = crate::formatters::content(bytes, &format!("{key}; charset=utf-8"));
        if key == "application/json" || key.ends_with("+json") {
            response.extensions_mut().insert(crate::cache::JsonEligible);
        }
        Ok(response)
    }
}
impl Nancy {
    pub fn serializers(mut self, serializers: Serializers) -> Self {
        self.environment = Arc::new(self.environment.updated(serializers));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}
