//! Explicit per-request observations, never response headers or a global model cache.
use crate::{BrowserResponse, Context};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// Reusable typed dependency/host, authentication and localization inputs.
#[derive(Clone, Default)]
pub struct BrowserFixture {
    pub(crate) extensions: http::Extensions,
    pub(crate) headers: http::HeaderMap,
    pub(crate) origin: Option<String>,
}
impl BrowserFixture {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn extension<T: Clone + Send + Sync + 'static>(mut self, value: T) -> Self {
        self.extensions.insert(value);
        self
    }
    pub fn header(mut self, name: &str, value: &str) -> Result<Self, crate::ConfigurationError> {
        let name = http::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| crate::ConfigurationError("invalid fixture header".into()))?;
        let value = value
            .parse()
            .map_err(|_| crate::ConfigurationError("invalid fixture header".into()))?;
        self.headers.insert(name, value);
        Ok(self)
    }
    pub fn origin(mut self, origin: &str) -> Result<Self, crate::ConfigurationError> {
        let browser = crate::Browser::new(()).origin(origin)?;
        self.origin = Some(browser.origin);
        Ok(self)
    }
}

#[derive(Clone, Default)]
pub struct TestMetadata {
    pub route_name: Option<String>,
    pub module_name: Option<String>,
    pub module_path: Option<String>,
    pub view_name: Option<String>,
    pub model: Option<Value>,
    pub model_truncated: bool,
}
impl std::fmt::Debug for TestMetadata {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestMetadata")
            .field("route_name", &self.route_name)
            .field("module_name", &self.module_name)
            .field("view_name", &self.view_name)
            .field("has_model", &self.model.is_some())
            .field("model_truncated", &self.model_truncated)
            .finish()
    }
}
#[derive(Clone, Default)]
pub(crate) struct Probe(Arc<Mutex<TestMetadata>>);
impl Probe {
    pub(crate) fn take(&self) -> TestMetadata {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}
pub(crate) fn route(ctx: &Context<'_>) {
    if let Some(probe) = ctx.extension::<Probe>() {
        let mut metadata = probe.0.lock().unwrap_or_else(|e| e.into_inner());
        metadata.route_name = ctx.route.name.clone();
        metadata.module_name = ctx.route.module_identity.clone();
        metadata.module_path = Some(ctx.route.module_prefix.clone());
    }
}
pub(crate) fn view(ctx: &Context<'_>, name: &str, model: &Value) {
    if let Some(probe) = ctx.extension::<Probe>() {
        let value = crate::output_limit::json(model, 65536)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let mut metadata = probe.0.lock().unwrap_or_else(|e| e.into_inner());
        metadata.view_name = Some(name.into());
        metadata.model_truncated = value.is_none();
        metadata.model = value;
    }
}
pub struct HtmlAssertions(scraper::Html);
impl HtmlAssertions {
    pub fn count(&self, selector: &str) -> Result<usize, &'static str> {
        let selector = scraper::Selector::parse(selector).map_err(|_| "invalid CSS selector")?;
        Ok(self.0.select(&selector).count())
    }
    pub fn text(&self, selector: &str) -> Result<Option<String>, &'static str> {
        let selector = scraper::Selector::parse(selector).map_err(|_| "invalid CSS selector")?;
        Ok(self
            .0
            .select(&selector)
            .next()
            .map(|element| element.text().collect()))
    }
    pub fn attribute(
        &self,
        selector: &str,
        attribute: &str,
    ) -> Result<Option<String>, &'static str> {
        let selector = scraper::Selector::parse(selector).map_err(|_| "invalid CSS selector")?;
        Ok(self
            .0
            .select(&selector)
            .next()
            .and_then(|element| element.value().attr(attribute).map(str::to_owned)))
    }
}
impl BrowserResponse {
    pub fn inspection(&self) -> Option<&TestMetadata> {
        self.extensions.get::<TestMetadata>()
    }
    pub fn html(&self) -> Result<HtmlAssertions, &'static str> {
        if self.body.len() > 4 * 1024 * 1024 {
            return Err("HTML assertion size limit exceeded");
        }
        Ok(HtmlAssertions(scraper::Html::parse_document(
            self.text().map_err(|_| "HTML is not UTF-8")?,
        )))
    }
    pub fn assert_selector(&self, selector: &str, count: usize) -> &Self {
        assert_eq!(
            self.html()
                .expect("invalid HTML")
                .count(selector)
                .expect("invalid selector"),
            count
        );
        self
    }
    pub fn assert_selector_text(&self, selector: &str, text: &str) -> &Self {
        assert_eq!(
            self.html()
                .expect("invalid HTML")
                .text(selector)
                .expect("invalid selector")
                .as_deref(),
            Some(text)
        );
        self
    }
    pub fn assert_view(&self, name: &str) -> &Self {
        assert_eq!(
            self.inspection()
                .expect("enable Browser::inspect")
                .view_name
                .as_deref(),
            Some(name)
        );
        self
    }
    pub fn assert_model(&self, model: &Value) -> &Self {
        let metadata = self.inspection().expect("enable Browser::inspect");
        assert!(!metadata.model_truncated, "model exceeds inspection limit");
        assert_eq!(metadata.model.as_ref(), Some(model));
        self
    }
    pub fn assert_module(&self, name: &str, path: &str) -> &Self {
        let metadata = self.inspection().expect("enable Browser::inspect");
        assert_eq!(metadata.module_name.as_deref(), Some(name));
        assert_eq!(metadata.module_path.as_deref(), Some(path));
        self
    }
}
