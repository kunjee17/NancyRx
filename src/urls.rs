//! Explicit application-base expansion and safe HTTP Link formatting.
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlError(pub &'static str);
impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for UrlError {}

/// Application base supplied by hosting configuration, never a module prefix.
#[derive(Clone, Debug)]
pub struct Url {
    base: String,
}
impl Url {
    pub fn new(base: &str) -> Result<Self, UrlError> {
        if !base.is_empty()
            && (!base.starts_with('/')
                || base.starts_with("//")
                || base.contains(['?', '#', '\\'])
                || base.bytes().any(|b| b <= 32 || b >= 127))
        {
            return Err(UrlError("invalid application base"));
        }
        Ok(Self {
            base: base.trim_end_matches('/').into(),
        })
    }
    /// Nancy's ~/ form expands against the application base. Other paths survive.
    pub fn expand(&self, path: &str) -> String {
        if let Some(suffix) = path.strip_prefix("~/") {
            format!("{}/{suffix}", self.base)
        } else {
            path.to_owned()
        }
    }
    /// Substitute raw parameter values into a template, escaping each as one segment.
    pub fn route(&self, template: &str, values: &[(&str, &str)]) -> Result<String, UrlError> {
        let mut output = String::new();
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            output.push_str(&rest[..start]);
            let Some(end) = rest[start + 1..].find('}') else {
                return Err(UrlError("unclosed placeholder"));
            };
            let name = &rest[start + 1..start + 1 + end];
            let value = values
                .iter()
                .find(|(key, _)| *key == name)
                .ok_or(UrlError("missing route value"))?
                .1;
            output.push_str(&encode_component(value));
            rest = &rest[start + end + 2..];
        }
        if rest.contains('}') {
            return Err(UrlError("unexpected closing brace"));
        }
        output.push_str(rest);
        Ok(self.expand(&output))
    }
}

/// UTF-8 percent encoding of a raw path segment or query component (RFC unreserved).
pub fn encode_component(value: &str) -> String {
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            result.push(byte as char);
        } else {
            use std::fmt::Write;
            write!(result, "%{byte:02X}").unwrap();
        }
    }
    result
}

#[derive(Default)]
pub struct HttpLinks {
    links: Vec<String>,
}
impl HttpLinks {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add(
        mut self,
        target: &str,
        relation: &str,
        parameters: &[(&str, &str)],
    ) -> Result<Self, UrlError> {
        if target.is_empty()
            || target.contains(['<', '>', '"', '\\'])
            || target.bytes().any(|b| b <= 32 || b >= 127)
        {
            return Err(UrlError("invalid link target"));
        }
        let mut params = parameters.to_vec();
        params.sort_by_key(|(name, _)| *name);
        let mut link = format!("<{target}>; rel={}", quote(relation)?);
        for (index, (name, value)) in params.iter().enumerate() {
            if name.is_empty()
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || name.eq_ignore_ascii_case("rel")
                || params[..index]
                    .iter()
                    .any(|(previous, _)| previous.eq_ignore_ascii_case(name))
            {
                return Err(UrlError("invalid or duplicate link parameter"));
            }
            link.push_str(&format!("; {name}={}", quote(value)?));
        }
        self.links.push(link);
        Ok(self)
    }
}
impl fmt::Display for HttpLinks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.links.join(", "))
    }
}
fn quote(value: &str) -> Result<String, UrlError> {
    if value.bytes().any(|b| !(32..127).contains(&b)) {
        return Err(UrlError("link parameter must be printable ASCII"));
    }
    Ok(format!(
        "\"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}
