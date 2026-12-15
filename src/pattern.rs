use crate::{Constraint, constraints::Registry};
use crate::{Parameters, context::decode_component, optional};
use regex::{Regex, RegexBuilder};
type Capture = (String, String, Option<Constraint>);

#[derive(Clone)]
enum Segment {
    Literal(String),
    Capture(String),
    Constrained {
        name: String,
        constraint: Constraint,
    },
    Greedy(String),
    Expression {
        regex: Regex,
        names: Vec<Capture>,
        greedy: bool,
    },
}
#[derive(Clone)]
pub(crate) struct Pattern {
    pub template: String,
    pub score: (usize, usize),
    pub shape: String,
    segments: Vec<Segment>,
}
impl Pattern {
    pub fn compile(template: &str, registry: &Registry) -> Self {
        assert!(template.len() <= 8192, "route template exceeds 8192 bytes");
        let parts = optional::segments(template);
        assert!(parts.len() <= 128, "route exceeds 128 segments");
        let (mut segments, mut shapes, mut names, mut score, mut greedy) =
            (Vec::new(), Vec::new(), Vec::new(), 0, 0);
        for (index, part) in parts.iter().enumerate() {
            let (segment, shape, weight) = compile_segment(part, registry);
            match &segment {
                Segment::Capture(name)
                | Segment::Greedy(name)
                | Segment::Constrained { name, .. } => add_name(&mut names, name),
                Segment::Expression {
                    names: captured, ..
                } => {
                    for (name, _, _) in captured {
                        add_name(&mut names, name);
                    }
                }
                _ => {}
            }
            if matches!(
                &segment,
                Segment::Greedy(_) | Segment::Expression { greedy: true, .. }
            ) {
                greedy += 1;
                if matches!(&segment, Segment::Expression { .. }) {
                    assert!(index + 1 == parts.len(), "whole-path regex must be last");
                }
            }
            segments.push(segment);
            shapes.push(shape);
            score += weight;
        }
        assert!(greedy <= 1, "multiple greedy captures are ambiguous");
        Self {
            template: template.into(),
            score: (parts.iter().filter(|p| !p.is_empty()).count(), score),
            shape: shapes.join("/"),
            segments,
        }
    }
    /// Captures are already decoded; segment boundaries remain those of the raw URI.
    pub fn capture(&self, path: &[String]) -> Option<Parameters> {
        match_segments(&self.segments, path, Parameters::default())
    }
}
pub(crate) fn decode_path(path: &str) -> Result<Vec<String>, ()> {
    path.strip_prefix('/')
        .ok_or(())?
        .split('/')
        .map(decode_component)
        .collect()
}
fn add_name(names: &mut Vec<String>, name: &str) {
    assert!(
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
        "invalid capture name: {name}"
    );
    assert!(
        !names.iter().any(|n| n == name),
        "duplicate capture name: {name}"
    );
    names.push(name.into());
}
fn compile_regex(source: &str) -> Regex {
    RegexBuilder::new(&format!(r"\A(?:{source})\z"))
        .size_limit(1024 * 1024)
        .dfa_size_limit(1024 * 1024)
        .nest_limit(64)
        .build()
        .unwrap_or_else(|error| {
            panic!("invalid route regex (Rust dialect: no look-around or backreferences): {error}")
        })
}
fn compile_segment(part: &str, registry: &Registry) -> (Segment, String, usize) {
    if optional::is_regex(part) {
        let greedy = part.starts_with("^(");
        let source = if greedy {
            part.strip_prefix('^')
                .and_then(|p| p.strip_suffix('$'))
                .expect("whole-path regex must end with ')$'")
        } else {
            part
        };
        let regex = compile_regex(source);
        let names: Vec<_> = regex
            .capture_names()
            .flatten()
            .map(|n| (n.to_owned(), n.to_owned(), None))
            .collect();
        let mut shape = source.to_owned();
        for (name, _, _) in &names {
            shape = shape
                .replace(&format!("(?<{name}>"), "(?:")
                .replace(&format!("(?P<{name}>"), "(?:");
        }
        return (
            Segment::Expression {
                regex,
                names,
                greedy,
            },
            format!("regex:{shape}"),
            if greedy { 100 } else { 1000 },
        );
    }
    if let Some(body) = part
        .strip_prefix('{')
        .and_then(|p| p.strip_suffix('}'))
        .filter(|b| !b.contains(['{', '}']))
    {
        if let Some(name) = body.strip_suffix('*') {
            return (Segment::Greedy(name.into()), "greedy".into(), 0);
        }
        if let Some((name, spec)) = body.split_once(':') {
            return (
                Segment::Constrained {
                    name: name.into(),
                    constraint: registry.compile(spec),
                },
                format!("constraint:{}", registry.signature(spec)),
                2000,
            );
        }
        return (Segment::Capture(body.into()), "capture".into(), 1000);
    }
    if !part.contains('{') {
        return (
            Segment::Literal(part.into()),
            format!("literal:{part}"),
            if part.is_empty() { 0 } else { 10000 },
        );
    }
    let (mut expression, mut rest, mut names, mut shape) =
        (String::new(), part, Vec::new(), String::new());
    while let Some(start) = rest.find('{') {
        let literal = &rest[..start];
        expression.push_str(&regex::escape(literal));
        shape.push_str(literal);
        let end = rest[start + 1..].find('}').expect("unclosed capture brace") + start + 1;
        let name = &rest[start + 1..end];
        assert!(
            !name.contains('*'),
            "greedy capture must occupy a whole segment"
        );
        let internal = format!("capture{}", names.len());
        expression.push_str(&format!("(?P<{internal}>(?s:.*))"));
        let (name, constraint) = if let Some((name, spec)) = name.split_once(':') {
            shape.push_str(&format!("{{:{}}}", registry.signature(spec)));
            (name, Some(registry.compile(spec)))
        } else {
            shape.push_str("{}");
            (name, None)
        };
        names.push((name.into(), internal, constraint));
        rest = &rest[end + 1..];
    }
    expression.push_str(&regex::escape(rest));
    shape.push_str(rest);
    (
        Segment::Expression {
            regex: compile_regex(&expression),
            names,
            greedy: false,
        },
        format!("composite:{shape}"),
        100,
    )
}
fn match_segments(
    segments: &[Segment],
    path: &[String],
    mut params: Parameters,
) -> Option<Parameters> {
    let Some((segment, rest)) = segments.split_first() else {
        return path.is_empty().then_some(params);
    };
    match segment {
        Segment::Greedy(name) => {
            for count in (1..=path.len()).rev() {
                if path[..count].iter().any(String::is_empty) {
                    continue;
                }
                let mut next = params.clone();
                next.insert(name.clone(), path[..count].join("/"));
                if let Some(result) = match_segments(rest, &path[count..], next) {
                    return Some(result);
                }
            }
            None
        }
        Segment::Expression {
            regex,
            names,
            greedy: true,
        } => {
            let value = path.join("/");
            if path.is_empty() {
                return None;
            }
            extract(regex, names, &value, &mut params)?;
            match_segments(rest, &[], params)
        }
        _ => {
            let (value, tail) = path.split_first()?;
            match segment {
                Segment::Literal(literal) if literal == value => {}
                Segment::Capture(name) if !value.is_empty() => {
                    params.insert(name.clone(), value.clone())
                }
                Segment::Constrained { name, constraint } if !value.is_empty() => {
                    params.insert_matched(name.clone(), constraint.apply(value)?);
                }
                Segment::Expression { regex, names, .. } => {
                    extract(regex, names, value, &mut params)?
                }
                _ => return None,
            }
            match_segments(rest, tail, params)
        }
    }
}
fn extract(regex: &Regex, names: &[Capture], value: &str, params: &mut Parameters) -> Option<()> {
    let captures = regex.captures(value)?;
    for (name, internal, constraint) in names {
        if let Some(value) = captures.name(internal) {
            if let Some(constraint) = constraint {
                params.insert_matched(name.clone(), constraint.apply(value.as_str())?);
            } else {
                params.insert(name.clone(), value.as_str());
            }
        }
    }
    Some(())
}
