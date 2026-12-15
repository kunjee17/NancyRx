use crate::Parameters;
use regex::{Regex, RegexBuilder};

#[derive(Clone)]
pub(crate) struct Pattern {
    pub template: String,
    pub score: (usize, usize),
    pub shape: String,
    expression: Regex,
    names: Vec<(String, String)>,
}
impl Pattern {
    pub fn compile(template: &str) -> Self {
        assert!(template.len() <= 8192, "route template exceeds 8192 bytes");
        let mut expression = String::from(r"\A");
        let mut shape = String::from(r"\A");
        let mut names: Vec<(String, String)> = Vec::new();
        let mut rest = template;
        let mut greedy = 0;
        while let Some(start) = rest.find('{') {
            expression.push_str(&regex::escape(&rest[..start]));
            shape.push_str(&regex::escape(&rest[..start]));
            let end = rest[start + 1..].find('}').expect("unclosed capture brace") + start + 1;
            let capture = &rest[start + 1..end];
            let (name, value) = if let Some(name) = capture.strip_suffix('*') {
                greedy += 1;
                assert!(
                    start == 0 || rest[..start].ends_with('/'),
                    "greedy capture must occupy a whole segment"
                );
                assert!(
                    end + 1 == rest.len() || rest[end + 1..].starts_with('/'),
                    "greedy capture must occupy a whole segment"
                );
                (name, "[^/]+(?:/[^/]+)*")
            } else {
                (capture, "[^/]+")
            };
            assert!(
                !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "invalid capture name: {name}"
            );
            assert!(
                !names.iter().any(|(existing, _)| existing == name),
                "duplicate capture name: {name}"
            );
            let internal = format!("capture{}", names.len());
            expression.push_str(&format!("(?P<{internal}>{value})"));
            shape.push_str(&format!("(?:{value})"));
            names.push((name.into(), internal));
            rest = &rest[end + 1..];
        }
        assert!(greedy <= 1, "multiple greedy captures are ambiguous");
        expression.push_str(&regex::escape(rest));
        expression.push_str(r"\z");
        shape.push_str(&regex::escape(rest));
        shape.push_str(r"\z");
        let expression = RegexBuilder::new(&expression)
            .size_limit(1024 * 1024)
            .dfa_size_limit(1024 * 1024)
            .nest_limit(64)
            .build()
            .unwrap_or_else(|error| panic!("invalid route {template}: {error}"));
        let segments: Vec<_> = template.split('/').filter(|s| !s.is_empty()).collect();
        let score = segments
            .iter()
            .map(|s| {
                if s.contains('*') {
                    0
                } else if s.contains('{') {
                    1000
                } else {
                    10000
                }
            })
            .sum();
        Self {
            template: template.into(),
            score: (segments.len(), score),
            expression,
            shape,
            names,
        }
    }
    /// Raw captures; the context performs exactly one UTF-8 percent decode.
    pub fn capture(&self, path: &str) -> Option<Parameters> {
        let captures = self.expression.captures(path)?;
        let mut result = Parameters::default();
        for (name, internal) in &self.names {
            if let Some(value) = captures.name(internal) {
                result.insert(name.clone(), value.as_str());
            }
        }
        Some(result)
    }
}
