use crate::{ComponentConfiguration, Context, Nancy, RequestError, Response};
use serde::Serialize;
use serde_json::Value;
use std::{
    any::Any,
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewRegistrationError(pub String);
impl std::fmt::Display for ViewRegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ViewRegistrationError {}
pub(crate) fn error(code: &str) -> RequestError {
    crate::formatters::failure(code)
}
#[derive(Clone, PartialEq, Eq)]
pub struct ViewSource {
    pub name: String,
    pub source: Arc<str>,
}
pub trait ViewSourceProvider: Send + Sync + 'static {
    fn sources(&self) -> Result<Vec<ViewSource>, ViewRegistrationError>;
}
pub trait ViewEngine: Send + Sync + 'static {
    fn extensions(&self) -> Vec<String>;
    fn initialize(&self) -> Result<(), ViewRegistrationError> {
        Ok(())
    }
    fn compile(&self, source: &ViewSource) -> Result<Arc<dyn ViewTemplate>, RequestError>;
    fn compile_sources(
        &self,
        source: &ViewSource,
        _sources: &[ViewSource],
    ) -> Result<Arc<dyn ViewTemplate>, RequestError> {
        self.compile(source)
    }
}
pub trait ViewTemplate: Send + Sync + 'static {
    fn render(&self, context: &ViewRenderContext<'_>) -> Result<String, RequestError>;
}
impl<F> ViewTemplate for F
where
    F: Fn(&ViewRenderContext<'_>) -> Result<String, RequestError> + Send + Sync + 'static,
{
    fn render(&self, context: &ViewRenderContext<'_>) -> Result<String, RequestError> {
        self(context)
    }
}
#[derive(Clone)]
pub struct ViewModel {
    value: Arc<Value>,
    original: Option<Arc<dyn Any + Send + Sync>>,
    name: String,
}
impl ViewModel {
    pub(crate) fn representation(
        value: Value,
        original: Arc<dyn Any + Send + Sync>,
        name: String,
    ) -> Self {
        Self {
            value: Arc::new(value),
            original: Some(original),
            name,
        }
    }
    pub fn new<T: Serialize + Send + Sync + 'static>(value: T) -> Result<Self, RequestError> {
        let representation =
            serde_json::to_value(&value).map_err(|_| error("view_model_serialization_failed"))?;
        Ok(Self {
            value: Arc::new(representation),
            original: Some(Arc::new(value)),
            name: inferred::<T>(),
        })
    }
    pub fn value(&self) -> &Value {
        &self.value
    }
    pub fn typed<T: 'static>(&self) -> Option<&T> {
        self.original.as_ref()?.downcast_ref()
    }
    pub fn from_value(value: Value) -> Self {
        Self {
            value: Arc::new(value),
            original: None,
            name: String::new(),
        }
    }
}
fn inferred<T>() -> String {
    std::any::type_name::<T>()
        .split('<')
        .next()
        .unwrap_or("Model")
        .rsplit("::")
        .next()
        .unwrap_or("Model")
        .trim_end_matches("Model")
        .into()
}
#[derive(Clone, Debug)]
pub struct ViewLimits {
    pub max_depth: usize,
    pub max_steps: usize,
    pub max_output_bytes: usize,
    pub max_render_bytes: usize,
    pub max_source_bytes: usize,
}
impl Default for ViewLimits {
    fn default() -> Self {
        Self {
            max_depth: 32,
            max_steps: 100000,
            max_output_bytes: 1024 * 1024,
            max_render_bytes: 8 * 1024 * 1024,
            max_source_bytes: 1024 * 1024,
        }
    }
}
#[derive(Clone, Default)]
pub struct ViewBag(pub Value);
type Helper = Arc<dyn Fn(&Context<'_>, &Value, &str) -> Result<String, RequestError> + Send + Sync>;
type Transform =
    Arc<dyn Fn(&str, &Context<'_>, &Value) -> Result<String, RequestError> + Send + Sync>;
#[derive(Clone)]
struct Engine {
    name: String,
    extensions: Vec<String>,
    engine: Arc<dyn ViewEngine>,
}
type Cache = Arc<Mutex<HashMap<String, Arc<dyn ViewTemplate>>>>;
#[derive(Clone)]
struct Provider {
    provider: Arc<dyn ViewSourceProvider>,
    names: Vec<String>,
}
#[doc = include_str!("../docs/views.md")]
#[derive(Clone)]
pub struct Views {
    sources: Arc<BTreeMap<String, ViewSource>>,
    providers: Arc<Vec<Provider>>,
    engines: Arc<Vec<Engine>>,
    compiled: Arc<BTreeMap<String, Arc<dyn ViewTemplate>>>,
    cache: Cache,
    helpers: Arc<BTreeMap<String, Helper>>,
    transforms: Arc<Vec<(String, Transform)>>,
    limits: ViewLimits,
}
impl Default for Views {
    fn default() -> Self {
        Self {
            sources: Arc::new(BTreeMap::new()),
            providers: Arc::new(vec![]),
            engines: Arc::new(vec![Engine {
                name: "jinja".into(),
                extensions: vec!["jinja".into(), "sshtml".into(), "html".into(), "htm".into()],
                engine: Arc::new(crate::jinja_views::JinjaEngine::default()),
            }]),
            compiled: Arc::new(BTreeMap::new()),
            cache: Arc::new(Mutex::new(HashMap::new())),
            helpers: Arc::new(BTreeMap::new()),
            transforms: Arc::new(vec![]),
            limits: ViewLimits::default(),
        }
    }
}
impl ComponentConfiguration for Views {}
pub(crate) fn name(value: &str) -> Result<String, ViewRegistrationError> {
    let value = value.trim_start_matches('/');
    if value.is_empty()
        || value.starts_with("__nancyrx_entry__/")
        || value.len() > 1024
        || value
            .bytes()
            .any(|b| b.is_ascii_control() || b == b'\\' || b == b':')
        || value
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Err(ViewRegistrationError("invalid logical view path".into()));
    }
    Ok(value.to_owned())
}
impl Views {
    pub fn engine_names(&self) -> Vec<String> {
        self.engines
            .iter()
            .map(|engine| engine.name.clone())
            .collect()
    }
    pub fn new() -> Self {
        Self::default()
    }
    fn invalidate(&mut self) {
        self.cache = Arc::new(Mutex::new(HashMap::new()));
    }
    pub fn template(
        mut self,
        path: &str,
        source: impl Into<Arc<str>>,
    ) -> Result<Self, ViewRegistrationError> {
        let path = name(path)?;
        let source = source.into();
        if source.len() > self.limits.max_source_bytes
            || self.sources.contains_key(&path)
            || self.compiled.contains_key(&path)
        {
            return Err(ViewRegistrationError(
                "duplicate or oversized view source".into(),
            ));
        }
        Arc::make_mut(&mut self.sources).insert(path.clone(), ViewSource { name: path, source });
        self.invalidate();
        Ok(self)
    }
    pub fn provider(
        mut self,
        provider: impl ViewSourceProvider,
    ) -> Result<Self, ViewRegistrationError> {
        let mut names = vec![];
        for source in provider.sources()? {
            names.push(name(&source.name)?);
            self = self.template(&source.name, source.source)?;
        }
        Arc::make_mut(&mut self.providers).push(Provider {
            provider: Arc::new(provider),
            names,
        });
        Ok(self)
    }
    fn refreshed(&self, ctx: &Context<'_>) -> Result<Self, RequestError> {
        let config = ctx
            .environment()
            .get::<crate::ViewConfiguration>()
            .cloned()
            .unwrap_or_default();
        if self.providers.is_empty() || (!config.runtime_discovery && !config.runtime_updates) {
            return Ok(self.clone());
        }
        let mut sources = self.sources.as_ref().clone();
        if config.runtime_updates {
            for provider in self.providers.iter() {
                for name in &provider.names {
                    sources.remove(name);
                }
            }
        }
        for provider in self.providers.iter() {
            for source in provider
                .provider
                .sources()
                .map_err(|_| error("view_provider_failed"))?
            {
                let path = name(&source.name).map_err(|_| error("invalid_view_source"))?;
                let known = provider.names.contains(&path);
                if (known && !config.runtime_updates) || (!known && !config.runtime_discovery) {
                    continue;
                }
                if source.source.len() > self.limits.max_source_bytes
                    || sources.contains_key(&path)
                    || self.compiled.contains_key(&path)
                {
                    return Err(error("duplicate_or_oversized_view_source"));
                }
                sources.insert(
                    path.clone(),
                    ViewSource {
                        name: path,
                        source: source.source,
                    },
                );
            }
        }
        let mut result = self.clone();
        if sources != *self.sources {
            result.sources = Arc::new(sources);
            result.invalidate();
        }
        Ok(result)
    }
    pub fn precompiled(
        mut self,
        path: &str,
        template: impl ViewTemplate,
    ) -> Result<Self, ViewRegistrationError> {
        let path = name(path)?;
        if self.sources.contains_key(&path) || self.compiled.contains_key(&path) {
            return Err(ViewRegistrationError("duplicate compiled view".into()));
        }
        Arc::make_mut(&mut self.compiled).insert(path, Arc::new(template));
        self.invalidate();
        Ok(self)
    }
    pub fn precompiled_typed<T: 'static>(
        self,
        path: &str,
        render: impl Fn(&T, &ViewRenderContext<'_>) -> Result<String, RequestError>
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, ViewRegistrationError> {
        self.precompiled(path, move |context: &ViewRenderContext<'_>| {
            let model = context
                .model
                .typed::<T>()
                .ok_or_else(|| error("compiled_view_model_mismatch"))?;
            render(model, context)
        })
    }
    pub fn engine(
        self,
        name: &str,
        engine: impl ViewEngine,
    ) -> Result<Self, ViewRegistrationError> {
        self.install_engine(name, engine, false)
    }
    pub fn replace_engine(
        self,
        name: &str,
        engine: impl ViewEngine,
    ) -> Result<Self, ViewRegistrationError> {
        self.install_engine(name, engine, true)
    }
    fn install_engine(
        mut self,
        name: &str,
        engine: impl ViewEngine,
        replace: bool,
    ) -> Result<Self, ViewRegistrationError> {
        let position = self.engines.iter().position(|e| e.name == name);
        if name.trim().is_empty() || position.is_some() != replace {
            return Err(ViewRegistrationError(
                "duplicate or empty view engine name".into(),
            ));
        }
        let extensions = engine.extensions();
        if extensions.is_empty()
            || extensions
                .iter()
                .any(|e| e.is_empty() || !e.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err(ViewRegistrationError(
                "invalid view engine extensions".into(),
            ));
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.initialize()))
            .map_err(|_| ViewRegistrationError("view engine initialization panicked".into()))??;
        let engine = Engine {
            name: name.into(),
            extensions,
            engine: Arc::new(engine),
        };
        let engines = Arc::make_mut(&mut self.engines);
        if let Some(index) = position {
            engines[index] = engine;
        } else {
            engines.push(engine);
        }
        self.invalidate();
        Ok(self)
    }
    pub fn limits(mut self, limits: ViewLimits) -> Result<Self, ViewRegistrationError> {
        if [
            limits.max_depth,
            limits.max_steps,
            limits.max_output_bytes,
            limits.max_render_bytes,
            limits.max_source_bytes,
        ]
        .contains(&0)
            || limits.max_depth > 64
            || self
                .sources
                .values()
                .any(|source| source.source.len() > limits.max_source_bytes)
        {
            return Err(ViewRegistrationError("invalid view limits".into()));
        }
        self.limits = limits;
        self.invalidate();
        Ok(self)
    }
    pub fn helper(
        mut self,
        name: &str,
        callback: impl Fn(&Context<'_>, &Value, &str) -> Result<String, RequestError>
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, ViewRegistrationError> {
        if name.is_empty() || self.helpers.contains_key(name) {
            return Err(ViewRegistrationError(
                "duplicate or empty view helper".into(),
            ));
        }
        Arc::make_mut(&mut self.helpers).insert(name.into(), Arc::new(callback));
        Ok(self)
    }
    pub fn transform(
        mut self,
        name: &str,
        callback: impl Fn(&str, &Context<'_>, &Value) -> Result<String, RequestError>
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, ViewRegistrationError> {
        if name.is_empty() || self.transforms.iter().any(|(n, _)| n == name) {
            return Err(ViewRegistrationError(
                "duplicate or empty view transform".into(),
            ));
        }
        Arc::make_mut(&mut self.transforms).push((name.into(), Arc::new(callback)));
        Ok(self)
    }
    pub fn sources(&self) -> impl Iterator<Item = &ViewSource> {
        self.sources.values()
    }
    fn engine_for(&self, path: &str) -> Result<&Engine, RequestError> {
        let ext = path.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        let mut matches = self.engines.iter().filter(|engine| {
            engine
                .extensions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(ext))
        });
        let first = matches
            .next()
            .ok_or_else(|| error("unsupported_view_engine"))?;
        if matches.next().is_some() {
            return Err(error("ambiguous_view_engine"));
        }
        Ok(first)
    }
    fn locate(
        &self,
        ctx: &Context<'_>,
        requested: &str,
        model: &ViewModel,
    ) -> Result<String, RequestError> {
        let requested = if requested.is_empty() {
            &model.name
        } else {
            requested
        };
        let requested = name(requested).map_err(|_| error("invalid_view_name"))?;
        let module = ctx.route.module_identity.as_deref().unwrap_or("");
        let path = ctx.route.module_prefix.trim_matches('/');
        let mut bases = vec![];
        if !path.is_empty() {
            if !module.is_empty() {
                bases.push(format!("views/{path}/{module}/{requested}"));
                bases.push(format!("{path}/{module}/{requested}"));
            }
            bases.push(format!("views/{path}/{requested}"));
            bases.push(format!("{path}/{requested}"));
        }
        if !module.is_empty() {
            bases.push(format!("views/{module}/{requested}"));
            bases.push(format!("{module}/{requested}"));
        }
        bases.push(format!("views/{requested}"));
        bases.push(requested);
        let culture = ctx
            .extension::<crate::RequestCulture>()
            .map(|c| c.name)
            .or_else(|| ctx.extension::<crate::ValidationLocale>().map(|c| c.0));
        let bases: Vec<_> = bases
            .into_iter()
            .flat_map(|base| {
                let alias = base
                    .strip_prefix("views/")
                    .map(|suffix| format!("Views/{suffix}"));
                std::iter::once(base).chain(alias)
            })
            .collect();
        for base in bases {
            let mut localized = vec![];
            if let Some(culture) = &culture {
                localized.push(localized_name(&base, culture));
                if let Some((language, _)) = culture.split_once('-') {
                    localized.push(localized_name(&base, language));
                }
            }
            localized.push(base);
            for base in localized {
                let explicit = base.rsplit('/').next().is_some_and(|n| n.contains('.'));
                let mut found: Vec<String> = self
                    .sources
                    .keys()
                    .chain(self.compiled.keys())
                    .filter(|key| {
                        if explicit {
                            key.as_str() == base
                        } else {
                            key.strip_prefix(&base).is_some_and(|suffix| {
                                suffix.starts_with('.') && !suffix[1..].contains('.')
                            })
                        }
                    })
                    .cloned()
                    .collect();
                found.sort();
                found.dedup();
                if found.len() > 1 {
                    return Err(error("ambiguous_view"));
                }
                if let Some(found) = found.pop() {
                    return Ok(found);
                }
            }
        }
        Err(error("view_not_found"))
    }
    fn compiled(&self, path: &str) -> Result<Arc<dyn ViewTemplate>, RequestError> {
        if let Some(compiled) = self.compiled.get(path) {
            return Ok(compiled.clone());
        }
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(compiled) = cache.get(path) {
            return Ok(compiled.clone());
        }
        let source = self
            .sources
            .get(path)
            .ok_or_else(|| error("view_not_found"))?;
        let compiled = crate::pipeline::protected(crate::ErrorStage::Rendering, || {
            self.engine_for(path)?
                .engine
                .compile_sources(source, &self.sources.values().cloned().collect::<Vec<_>>())
        })?;
        cache.insert(path.into(), compiled.clone());
        Ok(compiled)
    }
    pub fn render(
        &self,
        ctx: &Context<'_>,
        path: &str,
        model: ViewModel,
    ) -> Result<Response, RequestError> {
        let views = self.refreshed(ctx)?;
        let session = ctx.extension::<Session>().unwrap_or_default();
        ctx.insert(session.clone());
        let output = views.render_inner(ctx, path, &model, &BTreeMap::new(), &session)?;
        Ok(crate::html(output))
    }
    fn render_inner(
        &self,
        ctx: &Context<'_>,
        path: &str,
        model: &ViewModel,
        sections: &BTreeMap<String, String>,
        session: &Session,
    ) -> Result<String, RequestError> {
        let _guard = session.enter(&self.limits)?;
        let path = self.locate(ctx, path, model)?;
        #[cfg(feature = "testing")]
        if session
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .depth
            == 1
        {
            crate::testing::view(ctx, &path, model.value());
        }
        let template = self.compiled(&path)?;
        let context = ViewRenderContext {
            request: ctx,
            model,
            view_name: &path,
            views: self,
            sections,
            session,
        };
        crate::pipeline::protected(crate::ErrorStage::Rendering, || {
            let mut output = template.render(&context)?;
            for (_, transform) in self.transforms.iter() {
                output = transform(&output, ctx, model.value())?;
            }
            if output.len() > self.limits.max_output_bytes {
                return Err(error("view_output_limit"));
            }
            context.account(output.len())?;
            Ok(output)
        })
    }
}
fn localized_name(base: &str, culture: &str) -> String {
    match base.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}-{culture}.{ext}"),
        None => format!("{base}-{culture}"),
    }
}
#[derive(Default)]
struct Budget {
    depth: usize,
    steps: usize,
    bytes: usize,
}
#[derive(Clone, Default)]
struct Session(Arc<Mutex<Budget>>);
struct DepthGuard(Session);
impl Drop for DepthGuard {
    fn drop(&mut self) {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner()).depth -= 1;
    }
}
impl Session {
    fn enter(&self, limits: &ViewLimits) -> Result<DepthGuard, RequestError> {
        let mut budget = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if budget.depth >= limits.max_depth {
            return Err(error("view_recursion_limit"));
        }
        budget.depth += 1;
        Ok(DepthGuard(self.clone()))
    }
}
pub struct ViewRenderContext<'a> {
    pub request: &'a Context<'a>,
    pub model: &'a ViewModel,
    pub view_name: &'a str,
    views: &'a Views,
    sections: &'a BTreeMap<String, String>,
    session: &'a Session,
}
impl ViewRenderContext<'_> {
    pub fn sections(&self) -> &BTreeMap<String, String> {
        self.sections
    }
    pub(crate) fn bridge(&self) -> RenderBridge {
        RenderBridge {
            request: self.request.owned(),
            model: self.model.clone(),
            views: self.views.clone(),
            sections: self.sections.clone(),
            session: self.session.clone(),
        }
    }
    pub fn sources(&self) -> Vec<ViewSource> {
        self.views.sources.values().cloned().collect()
    }
    pub fn render(&self, name: &str, model: ViewModel) -> Result<String, RequestError> {
        self.views
            .render_inner(self.request, name, &model, self.sections, self.session)
    }
    pub fn render_sections(
        &self,
        name: &str,
        sections: &BTreeMap<String, String>,
    ) -> Result<String, RequestError> {
        self.views
            .render_inner(self.request, name, self.model, sections, self.session)
    }
    pub fn section(&self, name: &str) -> Option<&str> {
        self.sections.get(name).map(String::as_str)
    }
    pub fn source(&self, name: &str) -> Result<ViewSource, RequestError> {
        let path = self.views.locate(self.request, name, self.model)?;
        self.views
            .sources
            .get(&path)
            .cloned()
            .ok_or_else(|| error("view_source_not_found"))
    }
    pub fn helper(&self, name: &str, argument: &str) -> Result<String, RequestError> {
        self.step()?;
        if name == "AntiForgeryToken" && !self.views.helpers.contains_key(name) {
            return self.request.anti_forgery();
        }
        self.views
            .helpers
            .get(name)
            .ok_or_else(|| error("missing_view_helper"))?(
            self.request,
            self.model.value(),
            argument,
        )
    }
    pub fn limits(&self) -> &ViewLimits {
        &self.views.limits
    }
    pub fn step(&self) -> Result<(), RequestError> {
        self.account(0)
    }
    pub fn account(&self, bytes: usize) -> Result<(), RequestError> {
        let control = self.request.request_control();
        if control.cancellation_token().is_cancelled() {
            return Err(error("view_cancelled"));
        }
        if control
            .deadline()
            .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
        {
            return Err(error("view_deadline"));
        }
        let mut budget = self.session.0.lock().unwrap_or_else(|e| e.into_inner());
        budget.steps = budget.steps.saturating_add(1);
        budget.bytes = budget.bytes.saturating_add(bytes);
        if budget.steps > self.views.limits.max_steps
            || budget.bytes > self.views.limits.max_render_bytes
        {
            return Err(error("view_render_limit"));
        }
        Ok(())
    }
    pub fn context_value(&self) -> Value {
        serde_json::json!({"Request":{"Path":self.request.path(),"Method":self.request.method().as_str()},"ViewBag":self.request.extension::<ViewBag>().unwrap_or_default().0,"Culture":self.request.culture().name})
    }
}

#[derive(Clone)]
pub(crate) struct RenderBridge {
    request: Context<'static>,
    model: ViewModel,
    views: Views,
    sections: BTreeMap<String, String>,
    session: Session,
}
impl RenderBridge {
    pub(crate) fn text(&self, key: &str) -> Result<Option<String>, RequestError> {
        self.request.text(key)
    }
    pub(crate) fn helper(&self, name: &str, argument: &str) -> Result<String, RequestError> {
        let context = ViewRenderContext {
            request: &self.request,
            model: &self.model,
            views: &self.views,
            view_name: "",
            sections: &self.sections,
            session: &self.session,
        };
        context.helper(name, argument)
    }
    pub(crate) fn source(
        &self,
        name: &str,
        parent: Option<&str>,
    ) -> Result<ViewSource, RequestError> {
        if let Some((directory, _)) = parent.and_then(|p| p.rsplit_once('/'))
            && let Ok(path) =
                self.views
                    .locate(&self.request, &format!("{directory}/{name}"), &self.model)
            && let Some(source) = self.views.sources.get(&path)
        {
            return Ok(source.clone());
        }
        let path = self.views.locate(&self.request, name, &self.model)?;
        self.views
            .sources
            .get(&path)
            .cloned()
            .ok_or_else(|| error("view_source_not_found"))
    }
}

pub(crate) struct ViewOutput<'a, 'b> {
    context: &'a ViewRenderContext<'b>,
    bytes: Vec<u8>,
}
impl<'a, 'b> ViewOutput<'a, 'b> {
    pub(crate) fn new(context: &'a ViewRenderContext<'b>) -> Self {
        Self {
            context,
            bytes: vec![],
        }
    }
    pub(crate) fn finish(self) -> Result<String, RequestError> {
        String::from_utf8(self.bytes).map_err(|_| error("invalid_template_output"))
    }
}
impl std::io::Write for ViewOutput<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len()
            > self
                .context
                .limits()
                .max_output_bytes
                .saturating_sub(self.bytes.len())
        {
            return Err(std::io::Error::other("view output limit"));
        }
        self.context
            .account(bytes.len())
            .map_err(std::io::Error::other)?;
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl Context<'_> {
    pub fn view<T: Serialize + Send + Sync + 'static>(
        &self,
        name: &str,
        model: T,
    ) -> Result<Response, RequestError> {
        let value = crate::Serializers::current(self).value(self, &model)?;
        let model = ViewModel::representation(value, Arc::new(model), inferred::<T>());
        self.environment()
            .get::<Views>()
            .cloned()
            .unwrap_or_default()
            .render(self, name, model)
    }
    pub fn view_model<T: Serialize + Send + Sync + 'static>(
        &self,
        model: T,
    ) -> Result<Response, RequestError> {
        self.view("", model)
    }
}
impl Nancy {
    pub fn views(mut self, views: Views) -> Self {
        self.environment = Arc::new(self.environment.updated(views));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}

pub(crate) struct ViewProcessor;
impl crate::ResponseProcessor for ViewProcessor {
    fn media_types(&self) -> Vec<String> {
        vec!["text/html".into()]
    }
    fn matches(&self, context: &crate::ProcessorContext<'_>) -> crate::ProcessorMatch {
        self.try_matches(context).unwrap_or(crate::ProcessorMatch {
            model: crate::MatchResult::NoMatch,
            media: crate::MatchResult::Exact,
        })
    }
    fn try_matches(
        &self,
        context: &crate::ProcessorContext<'_>,
    ) -> Result<crate::ProcessorMatch, RequestError> {
        let views = context
            .request
            .environment()
            .get::<Views>()
            .cloned()
            .unwrap_or_default()
            .refreshed(context.request)?;
        let metadata = ViewModel {
            value: Arc::new(Value::Null),
            original: None,
            name: context.model_name().into(),
        };
        let available = if context.view.is_some() {
            true
        } else {
            match views.locate(context.request, "", &metadata) {
                Ok(_) => true,
                Err(error) if error.message == "view_not_found" => false,
                Err(error) => return Err(error),
            }
        };
        Ok(crate::ProcessorMatch {
            model: if available {
                crate::MatchResult::Exact
            } else {
                crate::MatchResult::NoMatch
            },
            media: crate::MatchResult::Exact,
        })
    }
    fn process(
        &self,
        context: &crate::ProcessorContext<'_>,
    ) -> Result<Option<Response>, RequestError> {
        let views = context
            .request
            .environment()
            .get::<Views>()
            .cloned()
            .unwrap_or_default();
        Ok(Some(views.render(
            context.request,
            context.view.unwrap_or(""),
            context.view_model()?,
        )?))
    }
}
