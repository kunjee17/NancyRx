use crate::{BindingError, Context, JsonConfiguration, StatusCode};
use serde::{
    Deserialize,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Number, Value};

pub(crate) fn supports(media: &str) -> bool {
    media.starts_with("application/json") || media == "text/json" || media.ends_with("+json")
}
pub(crate) fn body(ctx: &Context<'_>) -> Result<Value, BindingError> {
    let config = ctx
        .environment()
        .get::<JsonConfiguration>()
        .cloned()
        .unwrap_or_default();
    if ctx.body().len() > config.max_body_bytes {
        let mut error = BindingError::field("$", "body_limit");
        error.status = StatusCode::PAYLOAD_TOO_LARGE;
        return Err(error);
    }
    if ctx.body().iter().all(u8::is_ascii_whitespace) {
        return Err(BindingError::field("$", "empty_body"));
    }
    check_depth(ctx.body(), config.max_depth)?;
    serde_json::from_slice::<UniqueValue>(ctx.body())
        .map(|v| v.0)
        .map_err(|_| BindingError::field("$", "invalid_json"))
}
fn check_depth(bytes: &[u8], limit: usize) -> Result<(), BindingError> {
    let (mut depth, mut string, mut escaped) = (0usize, false, false);
    for &byte in bytes {
        if string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                string = false;
            }
        } else {
            match byte {
                b'"' => string = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > limit {
                        return Err(BindingError::field("$", "depth_limit"));
                    }
                }
                b'}' | b']' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    Ok(())
}
pub(crate) fn overlay(target: &mut Value, fields: Value) {
    if let (Value::Object(target), Value::Object(fields)) = (target, fields) {
        for (key, value) in fields {
            let key = target
                .keys()
                .find(|k| k.eq_ignore_ascii_case(&key))
                .cloned()
                .unwrap_or(key);
            if let Some(existing) = target.get_mut(&key) {
                if existing.is_object() && value.is_object() {
                    overlay(existing, value);
                } else if !value.is_null() {
                    *existing = value;
                }
            } else {
                target.insert(key, value);
            }
        }
    }
}
struct UniqueValue(Value);
impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ValueVisitor).map(Self)
    }
}
struct ValueVisitor;
impl<'de> Visitor<'de> for ValueVisitor {
    type Value = Value;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value with unique keys")
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Value, E> {
        Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("invalid number"))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.into()))
    }
    fn visit_string<E: de::Error>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element::<UniqueValue>()? {
            values.push(value.0);
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some((name, value)) = map.next_entry::<String, UniqueValue>()? {
            if values.insert(name, value.0).is_some() {
                return Err(de::Error::custom("duplicate JSON key"));
            }
        }
        Ok(Value::Object(values))
    }
}
