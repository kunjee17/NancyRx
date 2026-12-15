use crate::{
    ValidationContext, ValidationError, ValidationRegistrationError, ValidationResult, Validator,
};
use std::{cmp::Ordering, sync::Arc};

/// Declarative text constraints; use text_field to apply them to a typed getter.
#[derive(Clone, Debug)]
pub enum TextRule {
    Required,
    Length { min: usize, max: usize },
    Pattern(String),
}

/// Serializable descriptions for documentation or application-owned UI adapters.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct RuleDescription {
    pub field: String,
    pub code: String,
    pub message: String,
    pub parameters: std::collections::BTreeMap<String, String>,
}
type Check<T> = Arc<dyn Fn(&T, &ValidationContext<'_>) -> ValidationResult + Send + Sync>;
#[doc = include_str!("../docs/validation-rules.md")]
pub struct Rules<T> {
    checks: Vec<Check<T>>,
    descriptions: Vec<RuleDescription>,
}
impl<T> Clone for Rules<T> {
    fn clone(&self) -> Self {
        Self {
            checks: self.checks.clone(),
            descriptions: self.descriptions.clone(),
        }
    }
}
impl<T> Default for Rules<T> {
    fn default() -> Self {
        Self {
            checks: Vec::new(),
            descriptions: Vec::new(),
        }
    }
}
impl<T: 'static> Rules<T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn descriptions(&self) -> &[RuleDescription] {
        &self.descriptions
    }
    pub fn custom(
        mut self,
        check: impl Fn(&T, &ValidationContext<'_>) -> ValidationResult + Send + Sync + 'static,
    ) -> Self {
        self.checks.push(Arc::new(check));
        self
    }
    pub fn rule(
        self,
        field: &str,
        code: &str,
        message: &str,
        predicate: impl Fn(&T, &ValidationContext<'_>) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.described_rule(field, code, message, [], predicate)
    }
    fn described_rule<const N: usize>(
        mut self,
        field: &str,
        code: &str,
        message: &str,
        parameters: [(&str, String); N],
        predicate: impl Fn(&T, &ValidationContext<'_>) -> bool + Send + Sync + 'static,
    ) -> Self {
        let error = ValidationError::new(field, code, message);
        self.descriptions.push(RuleDescription {
            field: error.field.clone(),
            code: error.code.clone(),
            message: error.message.clone(),
            parameters: parameters.into_iter().map(|(k, v)| (k.into(), v)).collect(),
        });
        self.custom(move |value, ctx| {
            ValidationResult::new(if predicate(value, ctx) {
                vec![]
            } else {
                vec![error.clone()]
            })
        })
    }
    pub fn required(self, field: &str, get: impl Fn(&T) -> &str + Send + Sync + 'static) -> Self {
        self.rule(
            field,
            "required",
            "This field is required",
            move |value, _| !get(value).trim().is_empty(),
        )
    }
    pub fn length(
        self,
        field: &str,
        get: impl Fn(&T) -> &str + Send + Sync + 'static,
        min: usize,
        max: usize,
    ) -> Result<Self, ValidationRegistrationError> {
        if min > max {
            return Err(ValidationRegistrationError(
                "length minimum exceeds maximum".into(),
            ));
        }
        Ok(self.described_rule(
            field,
            "length",
            "Length is outside the allowed range",
            [("min", min.to_string()), ("max", max.to_string())],
            move |value, _| (min..=max).contains(&get(value).chars().count()),
        ))
    }
    pub fn pattern(
        self,
        field: &str,
        get: impl Fn(&T) -> &str + Send + Sync + 'static,
        pattern: &str,
    ) -> Result<Self, ValidationRegistrationError> {
        let regex = regex::Regex::new(&format!(r"\A(?:{pattern})\z"))
            .map_err(|_| ValidationRegistrationError("invalid validation pattern".into()))?;
        Ok(self.described_rule(
            field,
            "pattern",
            "Value does not match the required pattern",
            [("pattern", pattern.into())],
            move |value, _| get(value).is_empty() || regex.is_match(get(value)),
        ))
    }
    pub fn range<N>(
        self,
        field: &str,
        get: impl Fn(&T) -> N + Send + Sync + 'static,
        min: N,
        max: N,
    ) -> Result<Self, ValidationRegistrationError>
    where
        N: PartialOrd + Copy + Send + Sync + std::fmt::Display + 'static,
    {
        if !matches!(
            min.partial_cmp(&max),
            Some(Ordering::Less | Ordering::Equal)
        ) {
            return Err(ValidationRegistrationError(
                "invalid validation range".into(),
            ));
        }
        Ok(self.described_rule(
            field,
            "range",
            "Value is outside the allowed range",
            [("min", min.to_string()), ("max", max.to_string())],
            move |value, _| {
                let value = get(value);
                value >= min && value <= max
            },
        ))
    }
    pub fn text_field(
        self,
        field: &str,
        get: impl Fn(&T) -> &str + Send + Sync + 'static,
        rules: impl IntoIterator<Item = TextRule>,
    ) -> Result<Self, ValidationRegistrationError> {
        let get = Arc::new(get);
        let mut result = self;
        for rule in rules {
            let get = get.clone();
            result = match rule {
                TextRule::Required => result.required(field, move |v| get(v)),
                TextRule::Length { min, max } => result.length(field, move |v| get(v), min, max)?,
                TextRule::Pattern(pattern) => result.pattern(field, move |v| get(v), &pattern)?,
            };
        }
        Ok(result)
    }
    pub fn required_option<U: 'static>(
        self,
        field: &str,
        get: impl Fn(&T) -> Option<&U> + Send + Sync + 'static,
    ) -> Self {
        self.rule(
            field,
            "required",
            "This field is required",
            move |value, _| get(value).is_some(),
        )
    }
    pub fn include(mut self, other: Self) -> Self {
        self.checks.extend(other.checks);
        self.descriptions.extend(other.descriptions);
        self
    }
    pub fn when(
        self,
        predicate: impl Fn(&T, &ValidationContext<'_>) -> bool + Send + Sync + 'static,
        other: Self,
    ) -> Self {
        let mut result = self;
        result.descriptions.extend(other.descriptions.clone());
        result.custom(move |value, ctx| {
            if predicate(value, ctx) {
                other.validate(value, ctx)
            } else {
                ValidationResult::default()
            }
        })
    }
    pub fn nested<U: 'static>(
        self,
        field: &str,
        get: impl Fn(&T) -> &U + Send + Sync + 'static,
        rules: Rules<U>,
    ) -> Self {
        let mut result = self;
        result.add_nested_descriptions(field, &rules);
        let field = field.to_owned();
        result.custom(move |value, ctx| rules.validate(get(value), ctx).prefixed(&field))
    }
    pub fn optional<U: 'static>(
        self,
        field: &str,
        get: impl Fn(&T) -> Option<&U> + Send + Sync + 'static,
        rules: Rules<U>,
    ) -> Self {
        let mut result = self;
        result.add_nested_descriptions(field, &rules);
        let field = field.to_owned();
        result.custom(move |value, ctx| {
            get(value)
                .map(|child| rules.validate(child, ctx).prefixed(&field))
                .unwrap_or_default()
        })
    }
    pub fn each<U: 'static>(
        self,
        field: &str,
        get: impl Fn(&T) -> &[U] + Send + Sync + 'static,
        rules: Rules<U>,
    ) -> Self {
        let mut result = self;
        result.add_nested_descriptions(&format!("{field}.*"), &rules);
        let field = field.to_owned();
        result.custom(move |value, ctx| {
            let mut result = ValidationResult::default();
            for (index, item) in get(value).iter().enumerate() {
                result.extend(
                    rules
                        .validate(item, ctx)
                        .prefixed(&format!("{field}.{index}")),
                );
            }
            result
        })
    }
    fn add_nested_descriptions<U>(&mut self, prefix: &str, rules: &Rules<U>) {
        self.descriptions
            .extend(rules.descriptions.iter().cloned().map(|mut d| {
                d.field = if d.field == "$" {
                    prefix.into()
                } else {
                    format!("{prefix}.{}", d.field)
                };
                d
            }));
    }
    pub fn message(mut self, field: &str, code: &str, message: &str) -> Self {
        for d in &mut self.descriptions {
            if d.field.eq_ignore_ascii_case(field) && d.code == code {
                d.message = message.into();
            }
        }
        let (field, code, message) = (field.to_owned(), code.to_owned(), message.to_owned());
        let checks = std::mem::take(&mut self.checks);
        self.custom(move |value, ctx| {
            let mut result = ValidationResult::default();
            for check in &checks {
                result.extend(check(value, ctx));
            }
            for error in &mut result.errors {
                if error.field.eq_ignore_ascii_case(&field) && error.code == code {
                    error.message = message.clone();
                }
            }
            result
        })
    }
}
impl<T: 'static> Validator<T> for Rules<T> {
    fn validate(&self, model: &T, context: &ValidationContext<'_>) -> ValidationResult {
        let mut result = ValidationResult::default();
        for check in &self.checks {
            result.extend(check(model, context));
        }
        result
    }
    fn describe(&self) -> Vec<RuleDescription> {
        self.descriptions.clone()
    }
}
