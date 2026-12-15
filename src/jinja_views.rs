use crate::{RequestError, ViewEngine, ViewRenderContext, ViewSource, ViewTemplate};
use minijinja::{Environment, Error, ErrorKind, Value, value::Serde};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

type BundleKey = Vec<(String, Arc<str>)>;
type BundleCache = Arc<Mutex<HashMap<BundleKey, Arc<Environment<'static>>>>>;
#[derive(Clone)]
pub struct JinjaEngine {
    environment: Environment<'static>,
    extensions: Vec<String>,
    cache: BundleCache,
}
impl Default for JinjaEngine {
    fn default() -> Self {
        let mut environment = Environment::new();
        environment.set_auto_escape_callback(|_| minijinja::AutoEscape::Html);
        Self {
            environment,
            extensions: vec!["jinja".into(), "html".into(), "htm".into(), "sshtml".into()],
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}
impl JinjaEngine {
    pub fn from_environment(environment: Environment<'static>) -> Self {
        Self {
            environment,
            ..Self::default()
        }
    }
    pub fn extensions(mut self, extensions: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.extensions = extensions.into_iter().map(Into::into).collect();
        self.cache = Arc::new(Mutex::new(HashMap::new()));
        self
    }
    fn accepts(&self, name: &str) -> bool {
        name.rsplit_once('.').is_some_and(|(_, extension)| {
            self.extensions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(extension))
        })
    }
}
impl ViewEngine for JinjaEngine {
    fn extensions(&self) -> Vec<String> {
        self.extensions.clone()
    }
    fn compile(&self, source: &ViewSource) -> Result<Arc<dyn ViewTemplate>, RequestError> {
        self.compile_sources(source, std::slice::from_ref(source))
    }
    fn compile_sources(
        &self,
        source: &ViewSource,
        sources: &[ViewSource],
    ) -> Result<Arc<dyn ViewTemplate>, RequestError> {
        let key: BundleKey = sources
            .iter()
            .filter(|s| self.accepts(&s.name))
            .map(|s| (s.name.clone(), s.source.clone()))
            .collect();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let environment = if let Some(environment) = cache.get(&key) {
            environment.clone()
        } else {
            let mut environment = self.environment.clone();
            environment.set_loader(|_| Ok(None::<String>));
            for (name, source) in &key {
                environment
                    .add_template_owned(name.clone(), source.to_string())
                    .map_err(render_error)?;
            }
            let environment = Arc::new(environment);
            if cache.len() >= 4 {
                cache.clear();
            }
            cache.insert(key, environment.clone());
            environment
        };
        Ok(Arc::new(JinjaTemplate {
            environment,
            name: source.name.clone(),
            extensions: self.extensions.clone(),
        }))
    }
}
struct JinjaTemplate {
    environment: Arc<Environment<'static>>,
    name: String,
    extensions: Vec<String>,
}
impl ViewTemplate for JinjaTemplate {
    fn render(&self, context: &ViewRenderContext<'_>) -> Result<String, RequestError> {
        let mut environment = self.environment.as_ref().clone();
        environment.set_fuel(Some(
            environment
                .fuel()
                .unwrap_or(u64::MAX)
                .min(context.limits().max_steps as u64),
        ));
        environment.set_recursion_limit(
            environment
                .recursion_limit()
                .min(context.limits().max_depth.saturating_mul(10)),
        );
        let loader = context.bridge();
        let join = loader.clone();
        let extensions = self.extensions.clone();
        environment.set_path_join_callback(move |name, parent| {
            join.source(name, Some(parent))
                .map(|source| source.name.into())
                .unwrap_or_else(|_| name.to_string().into())
        });
        environment.set_loader(move |name| match loader.source(name, None) {
            Ok(source)
                if source.name.rsplit_once('.').is_some_and(|(_, ext)| {
                    extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
                }) =>
            {
                Ok(Some(source.source.to_string()))
            }
            _ => Ok(None::<String>),
        });
        let helpers = context.bridge();
        environment.add_function(
            "helper",
            move |name: String, argument: Option<String>| -> Result<String, Error> {
                helpers
                    .helper(&name, argument.as_deref().unwrap_or(""))
                    .map_err(helper_error)
            },
        );
        let csrf = context.bridge();
        let texts = context.bridge();
        environment.add_function("text", move |key: String| -> Result<String, Error> {
            texts
                .text(&key)
                .map(|text| text.unwrap_or(key))
                .map_err(helper_error)
        });
        environment.add_function("anti_forgery", move || -> Result<Value, Error> {
            csrf.helper("AntiForgeryToken", "")
                .map(Value::from_safe_string)
                .map_err(helper_error)
        });
        let base = context.request.application_base.clone();
        environment.add_function("url", move |path: String| -> Result<String, Error> {
            crate::Url::new(&base)
                .map(|url| url.expand(&path))
                .map_err(|_| Error::new(ErrorKind::InvalidOperation, "invalid application base"))
        });
        let mut data = context
            .model
            .value()
            .as_object()
            .cloned()
            .unwrap_or_default();
        data.insert("Model".into(), context.model.value().clone());
        data.insert(
            "Sections".into(),
            serde_json::to_value(context.sections())
                .map_err(|_| crate::views::error("invalid_view_sections"))?,
        );
        data.insert("Context".into(), context.context_value());
        data.insert(
            "ViewBag".into(),
            context
                .request
                .extension::<crate::ViewBag>()
                .unwrap_or_default()
                .0,
        );
        let mut output = crate::views::ViewOutput::new(context);
        environment
            .get_template(&self.name)
            .map_err(render_error)?
            .render_captured_to(Serde(&data), &mut output)
            .map_err(render_error)?;
        output.finish()
    }
}
fn helper_error(error: RequestError) -> Error {
    Error::new(
        ErrorKind::InvalidOperation,
        "application view helper failed",
    )
    .with_source(error)
}
fn render_error(error: Error) -> RequestError {
    use std::error::Error as _;
    let mut source = error.source();
    while let Some(error) = source {
        if let Some(error) = error.downcast_ref::<RequestError>() {
            return error.clone();
        }
        source = error.source();
    }
    crate::views::error("template_compile_or_render_failed")
}
