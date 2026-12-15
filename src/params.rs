use std::collections::HashMap;
use std::fmt;
use std::ops::Index;
use std::str::FromStr;

/// A present parameter may be explicitly null or hold text. Missing is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParameterValue {
    Null,
    Text(String),
}

impl From<String> for ParameterValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}
impl From<&str> for ParameterValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

/// A conversion failure. Values are deliberately omitted from diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterError {
    pub name: String,
    pub reason: &'static str,
}
impl fmt::Display for ParameterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "parameter {}: {}", self.name, self.reason)
    }
}
impl std::error::Error for ParameterError {}

/// Ordered values per name; scalar conversion rejects repeated values.
#[derive(Clone, Debug, Default)]
pub struct Parameters {
    values: HashMap<String, Vec<ParameterValue>>,
    typed: HashMap<String, http::Extensions>,
}

impl Parameters {
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<ParameterValue>) {
        let name = name.into();
        self.typed.remove(&name);
        self.values.insert(name, vec![value.into()]);
    }
    pub fn append(&mut self, name: impl Into<String>, value: impl Into<ParameterValue>) {
        let name = name.into();
        self.typed.remove(&name);
        self.values.entry(name).or_default().push(value.into());
    }
    pub fn typed<T: Send + Sync + 'static>(&self, name: &str) -> Option<&T> {
        self.typed.get(name)?.get::<T>()
    }
    pub(crate) fn insert_matched(&mut self, name: String, value: crate::ConstraintValue) {
        self.insert(name.clone(), value.text);
        self.typed.insert(name, value.typed);
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[ParameterValue])> {
        self.values
            .iter()
            .map(|(name, values)| (name.as_str(), values.as_slice()))
    }
    pub fn contains_key(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }
    pub fn values(&self, name: &str) -> &[ParameterValue] {
        self.values.get(name).map(Vec::as_slice).unwrap_or_default()
    }
    pub fn value(&self, name: &str) -> Option<&ParameterValue> {
        self.values(name).first()
    }
    pub fn get(&self, name: &str) -> Option<&str> {
        match self.value(name) {
            Some(ParameterValue::Text(value)) => Some(value),
            _ => None,
        }
    }
    pub fn parse<T: FromStr>(&self, name: &str) -> Result<Option<T>, ParameterError> {
        if self.values(name).len() > 1 {
            return Err(ParameterError {
                name: name.into(),
                reason: "multiple values require parse_all",
            });
        }
        match self.value(name) {
            Some(value) => convert(name, value),
            None => Ok(None),
        }
    }
    pub fn parse_all<T: FromStr>(&self, name: &str) -> Result<Vec<Option<T>>, ParameterError> {
        self.values(name)
            .iter()
            .map(|value| convert(name, value))
            .collect()
    }
    pub(crate) fn overlay(self, defaults: &Self) -> Self {
        let mut result = defaults.clone();
        result.values.extend(self.values);
        result.typed.extend(self.typed);
        result
    }
    pub(crate) fn from_query(query: &str) -> Result<Self, ()> {
        let mut result = Self::default();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            result.append(
                crate::context::decode_component(&name.replace('+', " "))?,
                crate::context::decode_component(&value.replace('+', " "))?,
            );
        }
        Ok(result)
    }
}

impl Index<&str> for Parameters {
    type Output = String;
    fn index(&self, name: &str) -> &String {
        match self.value(name) {
            Some(ParameterValue::Text(value)) => value,
            _ => panic!("missing or null parameter {name}; use get/parse for fallible access"),
        }
    }
}

fn convert<T: FromStr>(name: &str, value: &ParameterValue) -> Result<Option<T>, ParameterError> {
    match value {
        ParameterValue::Null => Ok(None),
        ParameterValue::Text(value) => value.parse().map(Some).map_err(|_| ParameterError {
            name: name.into(),
            reason: "invalid value for requested type",
        }),
    }
}
