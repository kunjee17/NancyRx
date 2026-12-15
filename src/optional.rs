use crate::Parameters;
use std::collections::HashSet;

/// Expand Nancy optional segments once at startup, keeping defaults per variant.
pub(crate) fn expand(path: &str) -> Vec<(String, Parameters)> {
    let mut variants = vec![(String::new(), Parameters::default())];
    let mut names = HashSet::new();
    for segment in path.strip_prefix('/').unwrap().split('/') {
        if !segment.contains('?') {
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
    let mut inside = false;
    for ch in path.chars() {
        match ch {
            '{' => {
                assert!(!inside, "nested capture braces");
                inside = true;
            }
            '}' => {
                assert!(inside, "unexpected closing capture brace");
                inside = false;
            }
            '?' => assert!(inside, "query is not allowed in a route path"),
            _ => {}
        }
    }
    assert!(!inside, "unclosed capture brace");
}
