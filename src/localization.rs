use crate::{ComponentConfiguration, Context, Nancy, RequestError, ResourceError};
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};
pub trait TextResourceProvider: Send + Sync + 'static {
    fn text(
        &self,
        context: &Context<'_>,
        culture: &str,
        key: &str,
    ) -> Result<Option<String>, RequestError>;
}
impl<F> TextResourceProvider for F
where
    F: Fn(&Context<'_>, &str, &str) -> Result<Option<String>, RequestError> + Send + Sync + 'static,
{
    fn text(
        &self,
        context: &Context<'_>,
        culture: &str,
        key: &str,
    ) -> Result<Option<String>, RequestError> {
        self(context, culture, key)
    }
}
#[derive(Clone)]
pub struct TextResources {
    default: String,
    values: Arc<BTreeMap<(String, String), String>>,
    providers: Arc<Vec<(String, Arc<dyn TextResourceProvider>)>>,
}
impl ComponentConfiguration for TextResources {}
impl TextResources {
    pub fn new(default: &str) -> Result<Self, ResourceError> {
        Ok(Self {
            default: crate::culture::normalize(default)?,
            values: Arc::new(BTreeMap::new()),
            providers: Arc::new(vec![]),
        })
    }
    pub fn insert(mut self, culture: &str, key: &str, value: &str) -> Result<Self, ResourceError> {
        let culture = crate::culture::normalize(culture)?;
        check_key(key)?;
        if value.len() > 16384 || self.values.contains_key(&(culture.clone(), key.into())) {
            return Err(ResourceError("duplicate or oversized text resource".into()));
        }
        Arc::make_mut(&mut self.values).insert((culture, key.into()), value.into());
        Ok(self)
    }
    pub fn json(mut self, culture: &str, source: &str) -> Result<Self, ResourceError> {
        if source.len() > 1024 * 1024 {
            return Err(ResourceError(
                "text resource document limit exceeded".into(),
            ));
        }
        let values: BTreeMap<String, String> = serde_json::from_str(source)
            .map_err(|_| ResourceError("invalid JSON text resources".into()))?;
        for (key, value) in values {
            self = self.insert(culture, &key, &value)?;
        }
        Ok(self)
    }
    pub fn provider(
        mut self,
        name: &str,
        provider: impl TextResourceProvider,
    ) -> Result<Self, ResourceError> {
        if name.is_empty() || self.providers.iter().any(|(n, _)| n == name) {
            return Err(ResourceError("empty or duplicate text provider".into()));
        }
        Arc::make_mut(&mut self.providers).push((name.into(), Arc::new(provider)));
        Ok(self)
    }
    pub fn text(&self, ctx: &Context<'_>, key: &str) -> Result<Option<String>, RequestError> {
        check_key(key).map_err(|_| failure("invalid_text_resource_key"))?;
        let culture = ctx.culture().name;
        let mut candidates = parents(&culture);
        for default in parents(&self.default) {
            if !candidates.contains(&default) {
                candidates.push(default);
            }
        }
        crate::pipeline::protected(crate::ErrorStage::Rendering, || {
            for culture in candidates {
                for (_, provider) in self.providers.iter() {
                    if let Some(value) = provider.text(ctx, &culture, key)? {
                        return checked_value(value).map(Some);
                    }
                }
                if let Some(value) = self.values.get(&(culture, key.into())) {
                    return Ok(Some(value.clone()));
                }
            }
            Ok(None)
        })
    }
    pub fn format<T: Serialize>(
        &self,
        ctx: &Context<'_>,
        key: &str,
        arguments: &T,
    ) -> Result<String, RequestError> {
        crate::pipeline::protected(crate::ErrorStage::Rendering, || {
            let source = self
                .text(ctx, key)?
                .ok_or_else(|| failure("text_resource_not_found"))?;
            let mut environment = minijinja::Environment::new();
            environment.set_undefined_behavior(minijinja::UndefinedBehavior::Strict);
            environment.set_fuel(Some(5000));
            environment.set_recursion_limit(32);
            environment
                .add_template_owned("localized.txt".to_owned(), source)
                .map_err(|_| failure("invalid_text_resource_format"))?;
            let mut output = TextOutput(vec![]);
            environment
                .get_template("localized.txt")
                .map_err(|_| failure("invalid_text_resource_format"))?
                .render_captured_to(minijinja::value::Serde(arguments), &mut output)
                .map_err(|_| failure("text_resource_format_failed"))?;
            String::from_utf8(output.0).map_err(|_| failure("invalid_text_resource_output"))
        })
    }
}
fn checked_value(value: String) -> Result<String, RequestError> {
    if value.len() > 16384 {
        Err(failure("text_resource_limit"))
    } else {
        Ok(value)
    }
}
fn check_key(key: &str) -> Result<(), ResourceError> {
    if key.is_empty() || key.len() > 1024 || key.chars().any(char::is_control) {
        Err(ResourceError("invalid text resource key".into()))
    } else {
        Ok(())
    }
}
fn parents(culture: &str) -> Vec<String> {
    let mut values = vec![culture.to_owned()];
    let mut current = culture;
    while let Some((parent, _)) = current.rsplit_once('-') {
        values.push(parent.into());
        current = parent;
    }
    values
}
fn failure(code: &str) -> RequestError {
    RequestError::new(crate::ErrorStage::Rendering, code)
}
struct TextOutput(Vec<u8>);
impl std::io::Write for TextOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > 65536_usize.saturating_sub(self.0.len()) {
            return Err(std::io::Error::other("localized text output limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl Context<'_> {
    pub fn text(&self, key: &str) -> Result<Option<String>, RequestError> {
        match self.environment().get::<TextResources>() {
            Some(resources) => resources.text(self, key),
            None => Ok(None),
        }
    }
    pub fn format_text<T: Serialize>(
        &self,
        key: &str,
        arguments: &T,
    ) -> Result<String, RequestError> {
        self.environment()
            .get::<TextResources>()
            .ok_or_else(|| failure("text_resources_not_configured"))?
            .format(self, key, arguments)
    }
}
impl Nancy {
    pub fn text_resources(mut self, resources: TextResources) -> Self {
        self.environment = Arc::new(self.environment.updated(resources));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}
