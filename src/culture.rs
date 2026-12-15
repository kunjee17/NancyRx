use crate::{ComponentConfiguration, Context, Nancy, RequestError, ResourceError};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CultureFormatting {
    pub decimal_separator: char,
    pub group_separator: char,
    pub date_pattern: String,
}
impl Default for CultureFormatting {
    fn default() -> Self {
        Self {
            decimal_separator: '.',
            group_separator: ',',
            date_pattern: "%Y-%m-%d".into(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestCulture {
    pub name: String,
    pub formatting: CultureFormatting,
}
impl RequestCulture {
    pub fn format_decimal(&self, value: crate::Decimal) -> String {
        value
            .to_string()
            .replace('.', &self.formatting.decimal_separator.to_string())
    }
}
#[derive(Clone, Debug)]
pub struct SessionCulture(pub String);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CultureSource {
    Form,
    Header,
    Session,
    Cookie,
    Path,
    Default,
}
type Convention = Arc<dyn Fn(&Context<'_>) -> Result<Option<String>, RequestError> + Send + Sync>;
#[doc = include_str!("../docs/localization.md")]
#[derive(Clone)]
pub struct Cultures {
    supported: Arc<Vec<String>>,
    default: String,
    sources: Vec<CultureSource>,
    custom: Arc<Vec<(String, Convention)>>,
    formats: Arc<BTreeMap<String, CultureFormatting>>,
}
impl ComponentConfiguration for Cultures {}
impl Cultures {
    pub fn new(
        supported: impl IntoIterator<Item = impl Into<String>>,
        default: &str,
    ) -> Result<Self, ResourceError> {
        let supported = supported
            .into_iter()
            .map(|s| normalize(&s.into()))
            .collect::<Result<Vec<_>, _>>()?;
        let default = normalize(default)?;
        if supported.is_empty() || !supported.contains(&default) {
            return Err(ResourceError("default culture must be supported".into()));
        }
        Ok(Self {
            supported: Arc::new(supported),
            default,
            sources: vec![
                CultureSource::Form,
                CultureSource::Header,
                CultureSource::Session,
                CultureSource::Cookie,
                CultureSource::Default,
            ],
            custom: Arc::new(vec![]),
            formats: Arc::new(BTreeMap::new()),
        })
    }
    pub fn sources(
        mut self,
        sources: impl IntoIterator<Item = CultureSource>,
    ) -> Result<Self, ResourceError> {
        let sources = sources.into_iter().collect::<Vec<_>>();
        if sources.is_empty()
            || sources
                .iter()
                .enumerate()
                .any(|(i, s)| sources[..i].contains(s))
        {
            return Err(ResourceError(
                "empty or duplicate culture convention".into(),
            ));
        }
        self.sources = sources;
        Ok(self)
    }
    pub fn path_culture(mut self) -> Self {
        self.sources.retain(|s| *s != CultureSource::Path);
        self.sources.insert(0, CultureSource::Path);
        self
    }
    pub fn formatting(
        mut self,
        culture: &str,
        format: CultureFormatting,
    ) -> Result<Self, ResourceError> {
        let culture = self
            .allowed(culture)
            .ok_or_else(|| ResourceError("unsupported formatting culture".into()))?;
        if format.decimal_separator.is_control()
            || format.group_separator.is_control()
            || format.date_pattern.len() > 128
            || format.date_pattern.chars().any(char::is_control)
        {
            return Err(ResourceError("invalid culture formatting".into()));
        }
        Arc::make_mut(&mut self.formats).insert(culture, format);
        Ok(self)
    }
    pub fn convention(
        mut self,
        name: &str,
        callback: impl Fn(&Context<'_>) -> Result<Option<String>, RequestError> + Send + Sync + 'static,
    ) -> Result<Self, ResourceError> {
        if name.is_empty() || self.custom.iter().any(|(n, _)| n == name) {
            return Err(ResourceError(
                "empty or duplicate culture convention".into(),
            ));
        }
        Arc::make_mut(&mut self.custom).push((name.into(), Arc::new(callback)));
        Ok(self)
    }
    fn allowed(&self, value: &str) -> Option<String> {
        let normalized = normalize(value).ok()?;
        self.supported.iter().find(|c| **c == normalized).cloned()
    }
    fn result(&self, name: String) -> RequestCulture {
        let formatting = self.formats.get(&name).cloned().unwrap_or_default();
        RequestCulture { name, formatting }
    }
    async fn select(&self, ctx: &Context<'_>) -> Result<(String, Option<http::Uri>), RequestError> {
        for (_, custom) in self.custom.iter() {
            if let Some(name) =
                crate::pipeline::protected(crate::ErrorStage::Before, || custom(ctx))?
                    .and_then(|name| self.allowed(&name))
            {
                return Ok((name, None));
            }
        }
        for source in &self.sources {
            let mut uri = None;
            let value = match source {
                CultureSource::Form => form_culture(ctx).await?,
                CultureSource::Header => header_culture(ctx),
                CultureSource::Session => ctx.extension::<SessionCulture>().map(|c| c.0),
                CultureSource::Cookie => cookie_culture(ctx),
                CultureSource::Path => {
                    let selected = self.path(ctx)?;
                    if let Some((name, rewritten)) = selected {
                        uri = Some(rewritten);
                        Some(name)
                    } else {
                        None
                    }
                }
                CultureSource::Default => Some(self.default.clone()),
            };
            if let Some(name) = value.and_then(|name| self.allowed(&name)) {
                return Ok((name, uri));
            }
        }
        Ok((self.default.clone(), None))
    }
    fn path(&self, ctx: &Context<'_>) -> Result<Option<(String, http::Uri)>, RequestError> {
        let Some(path) = ctx
            .environment()
            .get::<crate::RouteConfiguration>()
            .and_then(|config| config.strip_base(ctx.path()))
        else {
            return Ok(None);
        };
        let path = path.trim_start_matches('/');
        let (first, remaining) = path.split_once('/').unwrap_or((path, ""));
        let Some(name) = crate::context::decode_component(first)
            .ok()
            .and_then(|s| self.allowed(&s))
        else {
            return Ok(None);
        };
        let uri = format!(
            "{}/{}{}",
            ctx.application_base.trim_end_matches('/'),
            remaining,
            ctx.uri()
                .query()
                .map(|q| format!("?{q}"))
                .unwrap_or_default()
        );
        Ok(Some((
            name,
            uri.parse()
                .map_err(|_| crate::formatters::failure("invalid_culture_path"))?,
        )))
    }
}
pub(crate) fn normalize(value: &str) -> Result<String, ResourceError> {
    let parts = value.split('-').collect::<Vec<_>>();
    if parts.is_empty()
        || !(2..=8).contains(&parts[0].len())
        || !parts[0].bytes().all(|b| b.is_ascii_alphabetic())
        || parts.iter().skip(1).any(|part| {
            part.is_empty() || part.len() > 8 || !part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        || value.len() > 64
    {
        return Err(ResourceError("invalid culture name".into()));
    }
    Ok(parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            if index == 0 {
                part.to_ascii_lowercase()
            } else if part.len() == 2 {
                part.to_ascii_uppercase()
            } else if part.len() == 4 {
                let mut result = part.to_ascii_lowercase();
                result[..1].make_ascii_uppercase();
                result
            } else {
                part.to_ascii_lowercase()
            }
        })
        .collect::<Vec<_>>()
        .join("-"))
}
async fn form_culture(ctx: &Context<'_>) -> Result<Option<String>, RequestError> {
    let media = ctx
        .header("content-type")
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    let result = if media.eq_ignore_ascii_case("application/x-www-form-urlencoded") {
        crate::binding::form(ctx).map(|form| form.get("CurrentCulture").map(str::to_owned))
    } else if crate::multipart::supports(ctx) {
        ctx.multipart()
            .await
            .map(|form| form.fields.get("CurrentCulture").map(str::to_owned))
    } else {
        return Ok(None);
    };
    result.map_err(|error| {
        let mut failure =
            RequestError::new(crate::ErrorStage::Binding, "culture_form_binding_failed");
        failure.status = error.status;
        ctx.insert(error);
        failure
    })
}
fn cookie_culture(ctx: &Context<'_>) -> Option<String> {
    let mut value = None;
    for header in ctx.headers().get_all(http::header::COOKIE) {
        for cookie in cookie::Cookie::split_parse_encoded(header.to_str().ok()?).flatten() {
            if cookie.name() == "CurrentCulture" {
                if value.is_some() {
                    return None;
                }
                value = Some(cookie.value().to_owned());
            }
        }
    }
    value
}
fn header_culture(ctx: &Context<'_>) -> Option<String> {
    let mut choices = vec![];
    for header in ctx.headers().get_all(http::header::ACCEPT_LANGUAGE) {
        for entry in header.to_str().ok()?.split(',').take(128) {
            let mut parts = entry.trim().split(';');
            let name = parts.next()?.trim();
            let mut quality = Some(1000);
            if let Some(parameter) = parts.next() {
                quality = parameter.trim().strip_prefix("q=").and_then(quality_value);
            }
            if parts.next().is_some() {
                continue;
            }
            if let Some(quality) = quality.filter(|q| *q > 0) {
                choices.push((quality, name.to_owned()));
            }
        }
    }
    choices.sort_by_key(|(quality, _)| std::cmp::Reverse(*quality));
    choices.into_iter().next().map(|(_, name)| name)
}
fn quality_value(value: &str) -> Option<u16> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if !matches!(whole, "0" | "1")
        || fraction.len() > 3
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || whole == "1" && fraction.bytes().any(|b| b != b'0')
    {
        return None;
    }
    if whole == "1" {
        return Some(1000);
    }
    format!("{fraction:0<3}").parse().ok()
}
pub(crate) async fn prepare(ctx: &mut Context<'_>) -> Result<Option<http::Uri>, RequestError> {
    let Some(config) = ctx.environment().get::<Cultures>().cloned() else {
        return Ok(None);
    };
    let (name, uri) = config.select(ctx).await?;
    if ctx.extension::<crate::ValidationLocale>().is_none() {
        ctx.insert(crate::ValidationLocale(name.clone()));
    }
    ctx.insert(config.result(name));
    Ok(uri)
}
impl Context<'_> {
    pub fn culture(&self) -> RequestCulture {
        self.extension::<RequestCulture>()
            .unwrap_or_else(|| RequestCulture {
                name: self
                    .extension::<crate::ValidationLocale>()
                    .map(|l| l.0)
                    .unwrap_or_else(|| "en".into()),
                formatting: CultureFormatting::default(),
            })
    }
}
impl Nancy {
    pub fn cultures(mut self, cultures: Cultures) -> Self {
        self.environment = Arc::new(self.environment.updated(cultures));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}
