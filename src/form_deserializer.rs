use crate::BindingError;
use serde::de::{self, DeserializeSeed, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, str::FromStr};

pub(crate) struct Deserializer {
    pub value: Value,
    pub path: String,
    pub limit: usize,
    pub xml: bool,
}
impl Deserializer {
    fn error(&self, code: &'static str) -> BindingError {
        BindingError::field(&self.path, code)
    }
    fn scalar(&self) -> Result<&str, BindingError> {
        if self.xml && self.value.as_object().is_some_and(|m| m.is_empty()) {
            return Ok("");
        }
        self.value
            .as_str()
            .ok_or_else(|| self.error("expected_scalar"))
    }
    fn parse<T: FromStr>(&self) -> Result<T, BindingError> {
        self.scalar()?
            .parse()
            .map_err(|_| self.error("invalid_value"))
    }
    fn child(&self, value: Value, key: &str) -> Self {
        Self {
            value,
            path: if self.path == "$" {
                key.into()
            } else {
                format!("{}.{key}", self.path)
            },
            limit: self.limit,
            xml: self.xml,
        }
    }
}
macro_rules! number {
    ($($name:ident,$ty:ty,$visit:ident);* $(;)?)=>{$(
        fn $name<V:Visitor<'de>>(self,visitor:V)->Result<V::Value,BindingError> {
            if self.value.is_string() {visitor.$visit(self.parse::<$ty>()?).map_err(|e:BindingError|e.at(&self.path))}
            else {self.deserialize_any(visitor)}
        }
    )*};
}
impl<'de> de::Deserializer<'de> for Deserializer {
    type Error = BindingError;
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, BindingError> {
        let path = self.path.clone();
        let result = match self.value {
            Value::Null => visitor.visit_unit(),
            Value::Bool(v) => visitor.visit_bool(v),
            Value::String(v) => visitor.visit_string(v),
            Value::Number(n) => {
                if let Some(v) = n.as_i64() {
                    visitor.visit_i64(v)
                } else if let Some(v) = n.as_u64() {
                    visitor.visit_u64(v)
                } else {
                    visitor.visit_f64(n.as_f64().unwrap())
                }
            }
            Value::Array(values) => {
                if values.len() > self.limit {
                    return Err(BindingError::field(&path, "collection_limit"));
                }
                visitor.visit_seq(Sequence {
                    values: values.into_iter(),
                    index: 0,
                    path: path.clone(),
                    limit: self.limit,
                    xml: self.xml,
                })
            }
            Value::Object(values) => visitor.visit_map(Fields {
                values: values.into_iter(),
                current: None,
                path: path.clone(),
                limit: self.limit,
                xml: self.xml,
            }),
        };
        result.map_err(|error: BindingError| error.at(&path))
    }
    number! {deserialize_i8,i8,visit_i8;deserialize_i16,i16,visit_i16;deserialize_i32,i32,visit_i32;deserialize_i64,i64,visit_i64;deserialize_i128,i128,visit_i128;
    deserialize_u8,u8,visit_u8;deserialize_u16,u16,visit_u16;deserialize_u32,u32,visit_u32;deserialize_u64,u64,visit_u64;deserialize_u128,u128,visit_u128;}
    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, BindingError> {
        if self.value.is_string() {
            let value = self.parse::<f32>()?;
            if !value.is_finite() {
                return Err(self.error("invalid_value"));
            }
            visitor
                .visit_f32(value)
                .map_err(|e: BindingError| e.at(&self.path))
        } else {
            self.deserialize_any(visitor)
        }
    }
    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, BindingError> {
        if self.value.is_string() {
            let value = self.parse::<f64>()?;
            if !value.is_finite() {
                return Err(self.error("invalid_value"));
            }
            visitor
                .visit_f64(value)
                .map_err(|e: BindingError| e.at(&self.path))
        } else {
            self.deserialize_any(visitor)
        }
    }
    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, BindingError> {
        let value = match &self.value {
            Value::String(v) => match v.to_ascii_lowercase().as_str() {
                "true" | "on" | "1" => true,
                "false" | "off" | "0" => false,
                _ => return Err(self.error("invalid_boolean")),
            },
            Value::Array(v) if checkbox(v) => true,
            _ => return self.deserialize_any(visitor),
        };
        visitor
            .visit_bool(value)
            .map_err(|e: BindingError| e.at(&self.path))
    }
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, BindingError> {
        if self.value.is_null() {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }
    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, BindingError> {
        let (path, limit, xml) = (self.path, self.limit, self.xml);
        let values = match self.value {
            Value::Array(values) => values,
            value @ (Value::Object(_) | Value::String(_)) if xml => vec![value],
            Value::String(value) => value
                .split(',')
                .take(limit.saturating_add(1))
                .map(|v| Value::String(v.into()))
                .collect(),
            Value::Object(map) => indexed(map)?,
            _ => return Err(BindingError::field(&path, "expected_list")),
        };
        if values.len() > limit {
            return Err(BindingError::field(&path, "collection_limit"));
        }
        visitor.visit_seq(Sequence {
            values: values.into_iter(),
            index: 0,
            path,
            limit,
            xml,
        })
    }
    fn deserialize_struct<V: Visitor<'de>>(
        mut self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, BindingError> {
        if let Value::Object(map) = self.value {
            let mut normalized = Map::new();
            for (key, value) in map {
                let key = fields
                    .iter()
                    .find(|field| field.eq_ignore_ascii_case(&key))
                    .map_or(key.clone(), |f| (*f).into());
                if normalized.insert(key.clone(), value).is_some() {
                    return Err(BindingError::field(key, "duplicate_field").at(&self.path));
                }
            }
            self.value = Value::Object(normalized);
        }
        self.deserialize_any(visitor)
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, BindingError> {
        visitor.visit_newtype_struct(self)
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, BindingError> {
        let path = self.path;
        self.value
            .into_deserializer()
            .deserialize_enum(name, variants, visitor)
            .map_err(|_: serde_json::Error| BindingError::field(path, "invalid_enum"))
    }
    fn deserialize_ignored_any<V: Visitor<'de>>(
        self,
        visitor: V,
    ) -> Result<V::Value, BindingError> {
        visitor.visit_unit()
    }
    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, BindingError> {
        if self.xml && self.value.as_object().is_some_and(|m| m.is_empty()) {
            return visitor.visit_string(String::new());
        }
        self.deserialize_any(visitor)
    }
    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, BindingError> {
        self.deserialize_str(visitor)
    }
    serde::forward_to_deserialize_any! {char bytes byte_buf unit unit_struct tuple tuple_struct map identifier}
}
fn checkbox(values: &[Value]) -> bool {
    values.len() == 2
        && values
            .iter()
            .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")))
        && values
            .iter()
            .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("false")))
}
fn indexed(map: Map<String, Value>) -> Result<Vec<Value>, BindingError> {
    if map.keys().all(|key| key.parse::<u16>().is_ok()) {
        let sorted: BTreeMap<_, _> = map
            .into_iter()
            .map(|(key, value)| (key.parse::<u16>().unwrap(), value))
            .collect();
        return Ok(sorted.into_values().collect());
    }
    let mut rows: BTreeMap<u16, Map<String, Value>> = BTreeMap::new();
    for (name, values) in map {
        let Value::Object(values) = values else {
            return Err(BindingError::field(name, "expected_indexed_fields"));
        };
        for (index, value) in values {
            let index = index
                .parse::<u16>()
                .map_err(|_| BindingError::field(&name, "invalid_index"))?;
            rows.entry(index).or_default().insert(name.clone(), value);
        }
    }
    Ok(rows.into_values().map(Value::Object).collect())
}
struct Fields {
    values: serde_json::map::IntoIter,
    current: Option<(String, Value)>,
    path: String,
    limit: usize,
    xml: bool,
}
impl<'de> MapAccess<'de> for Fields {
    type Error = BindingError;
    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, BindingError> {
        self.current = self.values.next();
        self.current
            .as_ref()
            .map(|(key, _)| seed.deserialize(key.clone().into_deserializer()))
            .transpose()
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, BindingError> {
        let (key, value) = self
            .current
            .take()
            .ok_or_else(|| BindingError::field("$", "missing_key"))?;
        let parent = Deserializer {
            value: Value::Null,
            path: self.path.clone(),
            limit: self.limit,
            xml: self.xml,
        };
        seed.deserialize(parent.child(value, &key))
    }
}
struct Sequence {
    values: std::vec::IntoIter<Value>,
    index: usize,
    path: String,
    limit: usize,
    xml: bool,
}
impl<'de> SeqAccess<'de> for Sequence {
    type Error = BindingError;
    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, BindingError> {
        let Some(value) = self.values.next() else {
            return Ok(None);
        };
        let parent = Deserializer {
            value: Value::Null,
            path: self.path.clone(),
            limit: self.limit,
            xml: self.xml,
        };
        let child = parent.child(value, &self.index.to_string());
        self.index += 1;
        seed.deserialize(child).map(Some)
    }
}
