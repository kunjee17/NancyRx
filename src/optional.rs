use crate::Parameters;
use std::collections::HashSet;

/// Expand Nancy optional segments once at startup, keeping defaults per variant.
pub(crate) fn expand(path: &str) -> Vec<(String, Parameters)> {
    let mut variants = vec![(String::new(), Parameters::default())];
    let mut names = HashSet::new();
    for segment in segments(path) {
        if !segment.contains('?') || is_regex(segment) {
            if let Some(name) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                assert!(
                    names.insert(name.to_owned()),
                    "duplicate capture name: {name}"
                );
            }
            for (path, _) in &mut variants {
                path.push('/');
                path.push_str(segment);
            }
            continue;
        }
        let body = segment
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .expect("optional capture must occupy a whole segment");
        let (name, default) = body.split_once('?').unwrap();
        assert!(
            !name.is_empty()
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && !default.contains(['?', '{', '}']),
            "invalid optional capture: {segment}"
        );
        assert!(
            names.insert(name.to_owned()),
            "duplicate capture name: {name}"
        );
        assert!(
            variants.len() < 256,
            "at most eight optional segments are supported"
        );
        let mut provided = variants.clone();
        for (path, _) in &mut provided {
            path.push_str(&format!("/{{{name}}}"));
        }
        if !default.is_empty() {
            for (_, params) in &mut variants {
                params.insert(name, default);
            }
        }
        variants.extend(provided);
    }
    for (path, _) in &mut variants {
        if path.is_empty() {
            *path = "/".into();
        }
    }
    variants
}

pub(crate) fn validate(path: &str) {
    assert!(
        path.starts_with('/') && !path.contains('#'),
        "route path must start with '/' and contain no fragment"
    );
    for segment in segments(path) {
        if is_regex(segment) {
            continue;
        }
        let mut inside = false;
        for ch in segment.chars() {
            match ch {
                '{' => inside = true,
                '}' => inside = false,
                '?' => assert!(inside, "query is not allowed in a route path"),
                _ => {}
            }
        }
    }
}
/// Split only actual path delimiters, preserving regex groups/classes and captures.
pub(crate) fn segments(path: &str) -> Vec<&str> {
    let path = path
        .strip_prefix('/')
        .expect("route path must start with '/'");
    let mut result = Vec::new();
    let mut start = 0;
    let (mut parens, mut braces, mut class, mut escaped) = (0usize, 0usize, false, false);
    for (index, ch) in path.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if class {
            if ch == ']' {
                class = false;
            }
            continue;
        }
        match ch {
            '[' if parens > 0 => class = true,
            '(' if braces == 0 => parens += 1,
            ')' if braces == 0 => {
                assert!(parens > 0, "unmatched regex parenthesis");
                parens -= 1;
            }
            '{' if parens == 0 => {
                assert!(braces == 0, "nested capture braces");
                braces = 1;
            }
            '}' if parens == 0 => {
                assert!(braces == 1, "unexpected closing capture brace");
                braces = 0;
            }
            '/' if parens == 0 && braces == 0 => {
                result.push(&path[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    assert!(braces == 0, "unclosed capture brace");
    assert!(parens == 0 && !class, "unclosed regex group or class");
    result.push(&path[start..]);
    result
}
pub(crate) fn is_regex(segment: &str) -> bool {
    segment.starts_with('(') || segment.starts_with("^(")
}
