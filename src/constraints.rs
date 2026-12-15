use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime};
use http::Extensions;
use rust_decimal::Decimal;
use std::{collections::HashMap, str::FromStr, sync::Arc};
use uuid::Uuid;

/// A converted route value together with its original text.
#[derive(Clone, Debug)]
pub struct ConstraintValue {
    pub text: String,
    pub(crate) typed: Extensions,
}
impl ConstraintValue {
    pub fn new<T: Clone + Send + Sync + 'static>(text: impl Into<String>, value: T) -> Self {
        let mut typed = Extensions::new();
        typed.insert(value);
        Self {
            text: text.into(),
            typed,
        }
    }
}
type Matcher = Arc<dyn Fn(&str) -> Option<ConstraintValue> + Send + Sync>;
/// A constraint compiled once; returning None means this candidate does not match.
#[doc = include_str!("../docs/constraints.md")]
#[derive(Clone)]
pub struct Constraint(Matcher);
impl Constraint {
    pub fn new(f: impl Fn(&str) -> Option<ConstraintValue> + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }
    pub(crate) fn apply(&self, value: &str) -> Option<ConstraintValue> {
        (self.0)(value)
    }
}
type Factory = Arc<dyn Fn(&[String]) -> Result<Constraint, String> + Send + Sync>;
#[derive(Clone, Default)]
pub(crate) struct Registry {
    custom: HashMap<String, Factory>,
}
impl Registry {
    pub fn register(
        &mut self,
        name: &str,
        f: impl Fn(&[String]) -> Result<Constraint, String> + Send + Sync + 'static,
    ) {
        assert!(
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "invalid constraint name: {name}"
        );
        let normalized = name.to_ascii_lowercase();
        assert!(
            !BUILTINS.contains(&normalized.as_str()) && !self.custom.contains_key(&normalized),
            "duplicate or reserved constraint: {name}"
        );
        self.custom.insert(normalized, Arc::new(f));
    }
    pub fn signature(&self, spec: &str) -> String {
        let (name, args) = arguments(spec);
        format!("{}({})", name.to_ascii_lowercase(), args.join(","))
    }
    pub fn compile(&self, spec: &str) -> Constraint {
        let (name, args) = arguments(spec);
        let name = name.to_ascii_lowercase();
        let result = if let Some(factory) = self.custom.get(&name) {
            factory(&args)
        } else {
            builtin(&name, &args)
        };
        result.unwrap_or_else(|error| panic!("invalid constraint {spec}: {error}"))
    }
}
const BUILTINS: &[&str] = &[
    "int",
    "long",
    "decimal",
    "guid",
    "bool",
    "alpha",
    "datetime",
    "min",
    "max",
    "range",
    "minlength",
    "maxlength",
    "length",
    "version",
];
fn arguments(spec: &str) -> (&str, Vec<String>) {
    if let Some((name, rest)) = spec.split_once('(') {
        let rest = rest
            .strip_suffix(')')
            .expect("constraint arguments require closing ')'");
        assert!(
            !rest.contains(['(', ')']),
            "nested constraint arguments are unsupported"
        );
        (name, rest.split(',').map(|s| s.trim().to_owned()).collect())
    } else {
        (spec, Vec::new())
    }
}
fn no_args(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        Ok(())
    } else {
        Err("unexpected arguments".into())
    }
}
fn parsed<T: FromStr + Clone + Send + Sync + 'static>() -> Constraint {
    Constraint::new(|raw| {
        raw.trim()
            .parse::<T>()
            .ok()
            .map(|value| ConstraintValue::new(raw, value))
    })
}
fn builtin(name: &str, args: &[String]) -> Result<Constraint, String> {
    match name {
        "min" | "max" | "range" => numeric_bounds(name, args),
        "minlength" | "maxlength" | "length" => length_bounds(name, args),
        "datetime" => datetime(args),
        _ => {
            no_args(args)?;
            Ok(match name {
                "int" => parsed::<i32>(),
                "long" => parsed::<i64>(),
                "guid" => parsed::<Uuid>(),
                "version" => parsed::<RouteVersion>(),
                "decimal" => Constraint::new(|raw| {
                    decimal(raw).map(|value| ConstraintValue::new(raw, value))
                }),
                "bool" => Constraint::new(|raw| match raw.trim().to_ascii_lowercase().as_str() {
                    "true" => Some(ConstraintValue::new(raw, true)),
                    "false" => Some(ConstraintValue::new(raw, false)),
                    _ => None,
                }),
                "alpha" => Constraint::new(|raw| {
                    (!raw.is_empty() && raw.chars().all(char::is_alphabetic))
                        .then(|| ConstraintValue::new(raw, raw.to_owned()))
                }),
                _ => return Err("unknown constraint".into()),
            })
        }
    }
}
fn numeric_bounds(name: &str, args: &[String]) -> Result<Constraint, String> {
    let values = args
        .iter()
        .map(|s| {
            s.parse::<i32>()
                .map_err(|_| "bounds must be int32".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (min, max) = match (name, values.as_slice()) {
        ("min", [n]) => (*n, i32::MAX),
        ("max", [n]) => (i32::MIN, *n),
        ("range", [min, max]) => (*min, *max),
        _ => return Err("expected one bound, or two for range".into()),
    };
    if min > max {
        return Err("minimum exceeds maximum".into());
    }
    Ok(Constraint::new(move |raw| {
        let value = raw.trim().parse::<i32>().ok()?;
        (min..=max)
            .contains(&value)
            .then(|| ConstraintValue::new(raw, value))
    }))
}
fn length_bounds(name: &str, args: &[String]) -> Result<Constraint, String> {
    let values = args
        .iter()
        .map(|s| {
            s.parse::<i32>()
                .ok()
                .filter(|n| *n >= 0)
                .map(|n| n as u32)
                .ok_or_else(|| "length bounds must be nonnegative int32 values".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (min, max) = match (name, values.as_slice()) {
        ("minlength", [n]) => (*n, u32::MAX),
        ("maxlength" | "length", [n]) => (0, *n),
        ("length", [min, max]) => (*min, *max),
        _ => return Err("expected one length, or two for length range".into()),
    };
    if min > max {
        return Err("minimum exceeds maximum".into());
    }
    Ok(Constraint::new(move |raw| {
        let len = raw.encode_utf16().count() as u64;
        ((min as u64..=max as u64).contains(&len))
            .then(|| ConstraintValue::new(raw, raw.to_owned()))
    }))
}
fn decimal(raw: &str) -> Option<Decimal> {
    // Invariant NumberStyles.Number permits grouping and a trailing sign.
    let mut value = raw.trim().replace(',', "");
    if value.ends_with(['+', '-']) {
        if value.starts_with(['+', '-']) {
            return None;
        }
        let sign = value.pop()?;
        value.insert(0, sign);
    }
    if value
        .bytes()
        .any(|b| !b.is_ascii_digit() && !b"+-.".contains(&b))
    {
        return None;
    }
    Decimal::from_str_exact(&value).ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteVersion(pub Vec<u32>);
impl FromStr for RouteVersion {
    type Err = ();
    fn from_str(raw: &str) -> Result<Self, ()> {
        let parts = raw
            .split('.')
            .map(|s| {
                s.trim()
                    .parse::<i32>()
                    .ok()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(())
            })
            .collect::<Result<Vec<_>, _>>()?;
        if !(2..=4).contains(&parts.len()) {
            return Err(());
        }
        Ok(Self(parts))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteDateTime {
    Date(NaiveDate),
    Local(NaiveDateTime),
    Offset(DateTime<FixedOffset>),
}
fn datetime(args: &[String]) -> Result<Constraint, String> {
    let format = match args {
        [] => None,
        [format] => Some(date_format(format)?),
        _ => return Err("datetime expects zero or one format".into()),
    };
    Ok(Constraint::new(move |raw| {
        let value = if let Some(format) = &format {
            parse_date(raw, format)
        } else {
            DateTime::parse_from_rfc3339(raw)
                .ok()
                .filter(|d| (1..=9999).contains(&d.year()))
                .map(RouteDateTime::Offset)
                .or_else(|| parse_date(raw, "%Y-%m-%dT%H:%M:%S"))
                .or_else(|| parse_date(raw, "%Y-%m-%d %H:%M:%S"))
                .or_else(|| parse_date(raw, "%Y-%m-%d"))
        }?;
        Some(ConstraintValue::new(raw, value))
    }))
}
fn parse_date(raw: &str, format: &str) -> Option<RouteDateTime> {
    DateTime::parse_from_str(raw, format)
        .ok()
        .filter(|d| (1..=9999).contains(&d.year()))
        .map(RouteDateTime::Offset)
        .or_else(|| {
            NaiveDateTime::parse_from_str(raw, format)
                .ok()
                .filter(|d| (1..=9999).contains(&d.year()))
                .map(RouteDateTime::Local)
        })
        .or_else(|| {
            NaiveDate::parse_from_str(raw, format)
                .ok()
                .filter(|d| (1..=9999).contains(&d.year()))
                .map(RouteDateTime::Date)
        })
}
fn date_format(source: &str) -> Result<String, String> {
    if source.is_empty() {
        return Err("empty date format".into());
    }
    let format = if source.contains('%') {
        source.to_owned()
    } else {
        dotnet_format(source)?
    };
    if chrono::format::StrftimeItems::new(&format)
        .any(|item| matches!(item, chrono::format::Item::Error))
    {
        return Err("invalid date format".into());
    }
    Ok(format)
}
fn dotnet_format(mut source: &str) -> Result<String, String> {
    let mut output = String::new();
    const TOKENS: &[(&str, &str)] = &[
        ("yyyy", "%Y"),
        ("MMMM", "%B"),
        ("dddd", "%A"),
        ("MMM", "%b"),
        ("ddd", "%a"),
        ("fff", "%3f"),
        ("yy", "%y"),
        ("MM", "%m"),
        ("dd", "%d"),
        ("HH", "%H"),
        ("hh", "%I"),
        ("mm", "%M"),
        ("ss", "%S"),
        ("tt", "%p"),
        ("M", "%m"),
        ("d", "%d"),
        ("H", "%H"),
        ("m", "%M"),
        ("s", "%S"),
    ];
    while !source.is_empty() {
        if let Some(rest) = source.strip_prefix('\'') {
            let end = rest.find('\'').ok_or("unclosed date literal")?;
            output.push_str(&rest[..end]);
            source = &rest[end + 1..];
            continue;
        }
        if let Some((token, replacement)) =
            TOKENS.iter().find(|(token, _)| source.starts_with(token))
        {
            output.push_str(replacement);
            source = &source[token.len()..];
            continue;
        }
        let ch = source.chars().next().unwrap();
        if ch.is_alphabetic() {
            return Err(format!(
                "unsupported .NET date token {ch}; use a chrono % format"
            ));
        }
        output.push(ch);
        source = &source[ch.len_utf8()..];
    }
    Ok(output)
}
