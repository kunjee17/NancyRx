use crate::{BindingConfig, BindingError, BindingReport, CollectionUpdate, StatusCode};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
pub(crate) struct Operation {
    path: Vec<String>,
    change: Change,
}
enum Change {
    Set(Value),
    Truncate(usize),
}
impl Operation {
    pub fn name(&self) -> String {
        if self.path.is_empty() {
            "$".into()
        } else {
            self.path.join(".")
        }
    }
    pub fn get<'a>(&self, root: &'a Value) -> Option<&'a Value> {
        self.path.iter().try_fold(root, |value, key| match value {
            Value::Array(values) => values.get(key.parse::<usize>().ok()?),
            Value::Object(map) => map.get(key),
            _ => None,
        })
    }
    pub fn apply(&self, root: &mut Value) -> Result<(), BindingError> {
        let mut current = root;
        for (position, key) in self.path.iter().enumerate() {
            let last = position + 1 == self.path.len();
            match current {
                Value::Object(map) => {
                    if last && let Change::Set(value) = &self.change {
                        map.insert(key.clone(), value.clone());
                        return Ok(());
                    }
                    current = map
                        .get_mut(key)
                        .ok_or_else(|| BindingError::field(self.name(), "unknown_field"))?;
                }
                Value::Array(values) => {
                    let index = key
                        .parse::<usize>()
                        .map_err(|_| BindingError::field(self.name(), "invalid_index"))?;
                    if last
                        && index == values.len()
                        && let Change::Set(value) = &self.change
                    {
                        values.push(value.clone());
                        return Ok(());
                    }
                    current = values
                        .get_mut(index)
                        .ok_or_else(|| BindingError::field(self.name(), "index_gap"))?;
                }
                _ => return Err(BindingError::field(self.name(), "conflicting_shape")),
            }
        }
        match &self.change {
            Change::Set(value) => *current = value.clone(),
            Change::Truncate(length) => current
                .as_array_mut()
                .ok_or_else(|| BindingError::field(self.name(), "expected_list"))?
                .truncate(*length),
        }
        Ok(())
    }
}
type Convert<'a> = dyn Fn(&[String], Value) -> Result<Value, BindingError> + 'a;
pub(crate) struct Plan<'a> {
    config: &'a BindingConfig,
    report: &'a mut BindingReport,
    operations: Vec<Operation>,
    errors: Vec<crate::FieldError>,
    max_operations: usize,
    max_collection: usize,
    bounded: bool,
    convert: &'a Convert<'a>,
}
impl<'a> Plan<'a> {
    pub fn new(
        config: &'a BindingConfig,
        report: &'a mut BindingReport,
        limits: crate::BindingConfiguration,
        convert: &'a Convert<'a>,
    ) -> Self {
        Self {
            config,
            report,
            operations: Vec::new(),
            errors: Vec::new(),
            max_operations: limits.max_fields,
            max_collection: limits.max_collection,
            bounded: false,
            convert,
        }
    }
    pub fn finish(mut self) -> Result<Vec<Operation>, BindingError> {
        if self.bounded {
            let mut error = BindingError::field("$", "binding_operation_limit");
            error.status = StatusCode::PAYLOAD_TOO_LARGE;
            return Err(error);
        }
        if !self.errors.is_empty() && !self.config.ignore_errors {
            return Err(BindingError {
                fields: self.errors,
                status: StatusCode::BAD_REQUEST,
            });
        }
        self.report.ignored_errors.append(&mut self.errors);
        Ok(self.operations)
    }
    fn push(&mut self, operation: Operation) {
        if self.operations.len() >= self.max_operations {
            self.bounded = true;
        } else {
            self.operations.push(operation);
        }
    }
    pub fn visit(
        &mut self,
        existing: &Value,
        input: &Value,
        default: Option<&Value>,
        path: Vec<String>,
    ) {
        if self.bounded {
            return;
        }
        if !self.config.permits(&path) {
            self.report.skipped_fields.push(path.join("."));
            return;
        }
        match (existing, input) {
            (Value::Object(old), Value::Object(new)) => self.object(old, new, default, path),
            (Value::Array(old), _) => self.array(old, input, default, path),
            _ => self.leaf(existing, input, default, path),
        }
    }
    fn leaf(
        &mut self,
        existing: &Value,
        input: &Value,
        default: Option<&Value>,
        path: Vec<String>,
    ) {
        if !self.config.overwrite && !is_default(existing, default) {
            self.report.skipped_fields.push(path.join("."));
            return;
        }
        self.set(input.clone(), path);
    }
    fn set(&mut self, value: Value, path: Vec<String>) {
        let value = crate::binding_policy::filtered(value, &path, self.config);
        match (self.convert)(&path, value) {
            Ok(value) => self.push(Operation {
                change: Change::Set(value),
                path,
            }),
            Err(error) => self.errors.extend(error.fields),
        }
    }

    fn object(
        &mut self,
        old: &Map<String, Value>,
        new: &Map<String, Value>,
        default: Option<&Value>,
        path: Vec<String>,
    ) {
        let mut counts = std::collections::HashMap::new();
        for key in new.keys() {
            *counts.entry(key.to_ascii_lowercase()).or_insert(0usize) += 1;
        }
        let mut reported = std::collections::HashSet::new();
        for (key, value) in new {
            let Some((key, existing)) = old.iter().find(|(k, _)| k.eq_ignore_ascii_case(key))
            else {
                let mut skipped = path.clone();
                skipped.push(key.clone());
                self.report.skipped_fields.push(skipped.join("."));
                continue;
            };
            let mut child = path.clone();
            child.push(key.clone());
            if counts.get(&key.to_ascii_lowercase()).copied().unwrap_or(0) > 1 {
                if reported.insert(key.to_ascii_lowercase()) {
                    self.errors
                        .extend(BindingError::field(child.join("."), "duplicate_field").fields);
                }
                continue;
            }
            self.visit(existing, value, default.and_then(|d| d.get(key)), child);
        }
    }
    fn array(&mut self, old: &[Value], input: &Value, default: Option<&Value>, path: Vec<String>) {
        let updates = match collection(input, self.max_collection) {
            Ok(values) => values,
            Err(error) => {
                if error.fields.iter().any(|e| e.code == "collection_limit") {
                    self.bounded = true;
                }
                self.errors.extend(error.at(&path.join(".")).fields);
                return;
            }
        };
        let length = updates.len();
        let mut expected = old.len();
        for (index, value) in updates {
            let mut child = path.clone();
            child.push(index.to_string());
            if !self.config.permits(&child) {
                self.report.skipped_fields.push(child.join("."));
                continue;
            }
            if let Some(existing) = old.get(index) {
                self.visit(existing, &value, default.and_then(|d| d.get(index)), child);
            } else if index == expected {
                expected += 1;
                self.set(value, child);
            } else {
                self.errors
                    .extend(BindingError::field(child.join("."), "index_gap").fields);
            }
        }
        if self.config.collections == CollectionUpdate::Replace
            && self.config.overwrite
            && input.is_array()
        {
            self.push(Operation {
                path,
                change: Change::Truncate(length),
            });
        }
    }
}
fn is_default(value: &Value, default: Option<&Value>) -> bool {
    if let Some(default) = default {
        return value == default;
    }
    match value {
        Value::Null => true,
        Value::Bool(v) => !*v,
        Value::Number(v) => v.as_f64() == Some(0.0),
        Value::String(v) => v.is_empty(),
        Value::Array(v) => v.is_empty(),
        Value::Object(v) => v.is_empty(),
    }
}
fn collection(input: &Value, limit: usize) -> Result<BTreeMap<usize, Value>, BindingError> {
    let values = match input {
        Value::Array(values) => Ok(values.iter().cloned().enumerate().collect()),
        Value::String(value) => Ok(value
            .split(',')
            .take(limit.saturating_add(1))
            .enumerate()
            .map(|(i, v)| (i, Value::String(v.into())))
            .collect()),
        Value::Object(values) => indexed(values),
        _ => Err(BindingError::field("$", "expected_list")),
    }?;
    if values.len() > limit {
        return Err(BindingError::field("$", "collection_limit"));
    }
    Ok(values)
}
fn indexed(values: &Map<String, Value>) -> Result<BTreeMap<usize, Value>, BindingError> {
    if values.keys().all(|key| key.parse::<usize>().is_ok()) {
        return values
            .iter()
            .map(|(key, value)| Ok((key.parse().unwrap(), value.clone())))
            .collect();
    }
    let mut rows: BTreeMap<usize, Map<String, Value>> = BTreeMap::new();
    for (name, value) in values {
        let fields = value
            .as_object()
            .ok_or_else(|| BindingError::field(name, "expected_indexed_fields"))?;
        for (index, value) in fields {
            let index = index
                .parse()
                .map_err(|_| BindingError::field(name, "invalid_index"))?;
            rows.entry(index)
                .or_default()
                .insert(name.clone(), value.clone());
        }
    }
    Ok(rows
        .into_iter()
        .map(|(index, row)| (index, Value::Object(row)))
        .collect())
}
