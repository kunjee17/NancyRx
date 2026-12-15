use crate::{
    ComponentConfiguration, Context, IntoResponse, Nancy, RepresentationError, RequestError,
    Response, Serializers, StatusCode,
};
use serde::Serialize;
use std::{any::Any, collections::BTreeMap, sync::Arc};

type Render = Arc<dyn Fn(&Context<'_>, &str) -> Result<Response, RequestError> + Send + Sync>;
type Representation =
    Arc<dyn Fn(&Context<'_>) -> Result<serde_json::Value, RequestError> + Send + Sync>;
#[derive(Clone)]
struct Model {
    value: Arc<dyn Any + Send + Sync>,
    render: Render,
    representation: Representation,
    name: String,
}
fn model<T: Serialize + Send + Sync + 'static>(value: T) -> Model {
    let value = Arc::new(value);
    let render = value.clone();
    let representation = value.clone();
    Model {
        value,
        name: std::any::type_name::<T>()
            .split('<')
            .next()
            .unwrap_or("Model")
            .rsplit("::")
            .next()
            .unwrap_or("Model")
            .trim_end_matches("Model")
            .into(),
        representation: Arc::new(move |ctx| {
            Serializers::current(ctx).value(ctx, representation.as_ref())
        }),
        render: Arc::new(move |ctx, media| {
            Serializers::current(ctx).render(ctx, render.as_ref(), media)
        }),
    }
}
#[doc = include_str!("../docs/negotiation.md")]
#[derive(Clone)]
pub struct Negotiator {
    model: Model,
    specific: Vec<(String, Model)>,
    allowed: Vec<String>,
    view: Option<String>,
    headers: http::HeaderMap,
    status: Option<StatusCode>,
}
pub fn negotiate<T: Serialize + Send + Sync + 'static>(value: T) -> Negotiator {
    Negotiator {
        model: model(value),
        specific: vec![],
        allowed: vec!["*/*".into()],
        view: None,
        headers: http::HeaderMap::new(),
        status: None,
    }
}
impl Negotiator {
    pub fn for_media<T: Serialize + Send + Sync + 'static>(
        mut self,
        media: &str,
        value: T,
    ) -> Result<Self, RepresentationError> {
        self.specific
            .push((crate::serializers::media(media)?, model(value)));
        Ok(self)
    }
    pub fn allowed(
        mut self,
        media: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, RepresentationError> {
        self.allowed = media
            .into_iter()
            .map(|s| crate::serializers::media(s.as_ref()))
            .collect::<Result<_, _>>()?;
        Ok(self)
    }
    pub fn full_negotiation(mut self) -> Self {
        self.allowed = vec!["*/*".into()];
        self
    }
    pub fn view(mut self, name: impl Into<String>) -> Self {
        self.view = Some(name.into());
        self
    }
    pub fn status(mut self, status: StatusCode) -> Self {
        self.status = Some(status);
        self
    }
    pub fn header(mut self, name: &str, value: &str) -> Result<Self, http::Error> {
        self.headers.append(
            http::header::HeaderName::from_bytes(name.as_bytes())?,
            value.parse::<http::HeaderValue>()?,
        );
        Ok(self)
    }
    fn selected_model(&self, media: &str) -> &Model {
        self.specific
            .iter()
            .filter(|(range, _)| matches_media(range, media))
            .max_by_key(|(range, _)| specificity(range))
            .map(|(_, model)| model)
            .unwrap_or(&self.model)
    }
}
#[derive(Clone)]
struct Pending(Arc<Negotiator>);
impl IntoResponse for Negotiator {
    fn into_response(self) -> Response {
        let mut response = StatusCode::OK.into_response();
        response.extensions_mut().insert(Pending(Arc::new(self)));
        response
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchResult {
    NoMatch,
    DontCare,
    Exact,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessorMatch {
    pub model: MatchResult,
    pub media: MatchResult,
}
pub struct ProcessorContext<'a> {
    pub request: &'a Context<'a>,
    pub model: &'a (dyn Any + Send + Sync),
    pub media: &'a str,
    pub view: Option<&'a str>,
    owner: &'a Model,
}
impl ProcessorContext<'_> {
    pub fn model_name(&self) -> &str {
        &self.owner.name
    }
    pub fn view_model(&self) -> Result<crate::ViewModel, RequestError> {
        Ok(crate::ViewModel::representation(
            (self.owner.representation)(self.request)?,
            self.owner.value.clone(),
            self.owner.name.clone(),
        ))
    }
}
pub trait ResponseProcessor: Send + Sync + 'static {
    fn media_types(&self) -> Vec<String>;
    fn extensions(&self) -> Vec<(String, String)> {
        vec![]
    }
    fn matches(&self, context: &ProcessorContext<'_>) -> ProcessorMatch;
    fn try_matches(&self, context: &ProcessorContext<'_>) -> Result<ProcessorMatch, RequestError> {
        Ok(self.matches(context))
    }
    fn process(&self, context: &ProcessorContext<'_>) -> Result<Option<Response>, RequestError>;
}
#[derive(Clone)]
struct Processor {
    name: String,
    media: Vec<String>,
    extensions: Vec<(String, String)>,
    callback: Arc<dyn ResponseProcessor>,
}
#[derive(Clone, Default)]
pub struct ResponseProcessors(Arc<Vec<Processor>>);
impl ComponentConfiguration for ResponseProcessors {}
impl ResponseProcessors {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register(
        self,
        name: &str,
        processor: impl ResponseProcessor,
    ) -> Result<Self, RepresentationError> {
        self.install(name, processor, false)
    }
    pub fn replace(
        self,
        name: &str,
        processor: impl ResponseProcessor,
    ) -> Result<Self, RepresentationError> {
        self.install(name, processor, true)
    }
    fn install(
        mut self,
        name: &str,
        processor: impl ResponseProcessor,
        replace: bool,
    ) -> Result<Self, RepresentationError> {
        let position = self.0.iter().position(|p| p.name == name);
        if name.trim().is_empty() || position.is_some() != replace {
            return Err(RepresentationError(
                "duplicate or missing processor name".into(),
            ));
        }
        let media = processor
            .media_types()
            .iter()
            .map(|m| crate::serializers::media(m))
            .collect::<Result<Vec<_>, _>>()?;
        if media.iter().any(|m| m.contains('*')) {
            return Err(RepresentationError(
                "processor media must be concrete".into(),
            ));
        }
        let extensions = processor.extensions();
        for (ext, mime) in &extensions {
            valid_extension(ext)?;
            crate::serializers::media(mime)?;
        }
        let entry = Processor {
            name: name.into(),
            media,
            extensions,
            callback: Arc::new(processor),
        };
        let entries = Arc::make_mut(&mut self.0);
        if let Some(index) = position {
            entries[index] = entry;
        } else {
            entries.push(entry);
        }
        Ok(self)
    }
}
type Coercion = Arc<dyn Fn(&Context<'_>, &str) -> String + Send + Sync>;
#[derive(Clone)]
pub struct NegotiationConfiguration {
    pub coerce_blank: bool,
    pub boost_html: bool,
    pub coerce_browsers: bool,
    pub extensions_enabled: bool,
    mappings: BTreeMap<String, String>,
    coercions: Vec<Coercion>,
}
impl Default for NegotiationConfiguration {
    fn default() -> Self {
        Self {
            coerce_blank: true,
            boost_html: true,
            coerce_browsers: false,
            extensions_enabled: true,
            mappings: [
                ("json".into(), "application/json".into()),
                ("xml".into(), "application/xml".into()),
            ]
            .into(),
            coercions: vec![],
        }
    }
}
impl ComponentConfiguration for NegotiationConfiguration {}
fn valid_extension(ext: &str) -> Result<(), RepresentationError> {
    if ext.is_empty() || !ext.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        Err(RepresentationError("invalid media extension".into()))
    } else {
        Ok(())
    }
}
impl NegotiationConfiguration {
    pub fn mapping(mut self, extension: &str, media: &str) -> Result<Self, RepresentationError> {
        valid_extension(extension)?;
        self.mappings.insert(
            extension.to_ascii_lowercase(),
            crate::serializers::media(media)?,
        );
        Ok(self)
    }
    pub fn coerce(
        mut self,
        callback: impl Fn(&Context<'_>, &str) -> String + Send + Sync + 'static,
    ) -> Self {
        self.coercions.push(Arc::new(callback));
        self
    }
}
impl Nancy {
    pub fn response_processors(mut self, processors: ResponseProcessors) -> Self {
        self.environment = Arc::new(self.environment.updated(processors));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
    pub fn negotiation(mut self, configuration: NegotiationConfiguration) -> Self {
        self.environment = Arc::new(self.environment.updated(configuration));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}
#[derive(Clone, Debug)]
pub struct OriginalRequestUri(pub http::Uri);
#[derive(Clone)]
pub(crate) struct ExtensionMedia(pub String);
pub(crate) fn extension(ctx: &Context<'_>, path: &str) -> Option<(String, String)> {
    let config = ctx
        .environment()
        .get::<NegotiationConfiguration>()
        .cloned()
        .unwrap_or_default();
    if !config.extensions_enabled {
        return None;
    }
    let (base, ext) = path.rsplit_once('.')?;
    if ext.contains('/') {
        return None;
    }
    let media = config
        .mappings
        .get(&ext.to_ascii_lowercase())
        .cloned()
        .or_else(|| {
            ctx.environment()
                .get::<ResponseProcessors>()
                .and_then(|ps| {
                    ps.0.iter()
                        .flat_map(|p| &p.extensions)
                        .find(|(e, _)| e.eq_ignore_ascii_case(ext))
                        .map(|(_, m)| m.clone())
                })
        })?;
    Some((base.into(), media))
}
impl Context<'_> {
    pub fn original_uri(&self) -> &http::Uri {
        self.upstream
            .get::<OriginalRequestUri>()
            .map(|o| &o.0)
            .unwrap_or(self.uri())
    }
}

struct Accept {
    range: String,
    q: u16,
    order: usize,
}
fn quality(value: &str) -> Option<u16> {
    if value == "0" {
        return Some(0);
    }
    if value == "1" {
        return Some(1000);
    }
    let (whole, decimal) = value.split_once('.')?;
    if !["0", "1"].contains(&whole)
        || decimal.len() > 3
        || !decimal.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let fraction = if decimal.is_empty() {
        0
    } else {
        decimal.parse::<u16>().ok()? * 10u16.pow(3 - decimal.len() as u32)
    };
    if whole == "1" {
        if fraction == 0 { Some(1000) } else { None }
    } else {
        Some(fraction)
    }
}
fn parse_accept(value: &str) -> Vec<Accept> {
    if value.len() > 16384 || value.bytes().filter(|b| *b == b',').count() >= 128 {
        return vec![];
    }
    value
        .split(',')
        .take(128)
        .enumerate()
        .filter_map(|(order, item)| {
            let mut pieces = item.split(';');
            let range = crate::serializers::media(pieces.next()?.trim()).ok()?;
            let mut q = 1000;
            let mut found = false;
            for parameter in pieces {
                let (key, value) = parameter.trim().split_once('=')?;
                if key.eq_ignore_ascii_case("q") {
                    if found {
                        return None;
                    }
                    q = quality(value.trim())?;
                    found = true;
                }
            }
            Some(Accept { range, q, order })
        })
        .collect()
}
fn specificity(range: &str) -> usize {
    if range == "*/*" {
        0
    } else if range.ends_with("/*") {
        1
    } else if range.contains("/*+") {
        2
    } else {
        3
    }
}
pub(crate) fn matches_media(range: &str, media: &str) -> bool {
    if range == media || range == "*/*" {
        return true;
    }
    let Some((a, b)) = range.split_once('/') else {
        return false;
    };
    let Some((c, d)) = media.split_once('/') else {
        return false;
    };
    (a == "*" || a == c)
        && (b == "*"
            || b.strip_prefix("*+")
                .is_some_and(|suffix| d.ends_with(&format!("+{suffix}"))))
}
fn accepts(ctx: &Context<'_>) -> Vec<Accept> {
    if let Some(media) = ctx.extension::<ExtensionMedia>() {
        return parse_accept(&media.0);
    }
    let config = ctx
        .environment()
        .get::<NegotiationConfiguration>()
        .cloned()
        .unwrap_or_default();
    let mut raw = ctx
        .headers()
        .get_all(http::header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect::<Vec<_>>()
        .join(",");
    for coerce in &config.coercions {
        raw = coerce(ctx, &raw);
    }
    let mut accepts = parse_accept(&raw);
    if config.coerce_blank && raw.trim().is_empty() {
        accepts = parse_accept("text/html, */*;q=0.9");
    }
    if config.coerce_browsers
        && accepts.len() > 1
        && ctx.header("user-agent").is_some_and(|ua| {
            ["MSIE 6", "MSIE 7", "MSIE 8", "AppleWebKit"]
                .iter()
                .any(|s| ua.contains(s))
        })
    {
        let top = accepts.iter().map(|a| a.q).max().unwrap_or(0);
        if !accepts.iter().any(|a| a.range == "text/html" && a.q == top)
            && !accepts.iter().any(|a| a.range == "text/html" && a.q == 0)
        {
            accepts = parse_accept("text/html, */*;q=0.9");
        }
    }
    if config.boost_html {
        for accept in &mut accepts {
            if accept.range == "text/html" && accept.q > 0 && accept.q < 1000 {
                accept.q = (accept.q + 200).min(1000);
            }
        }
    }
    accepts
}
struct Candidate<'a> {
    media: String,
    processor: Option<&'a Processor>,
    quality: u16,
    order: usize,
    model: MatchResult,
    matched: MatchResult,
}
fn candidates<'a>(
    ctx: &Context<'_>,
    plan: &Negotiator,
    processors: &'a ResponseProcessors,
    accepts: &[Accept],
) -> Result<Vec<Candidate<'a>>, RequestError> {
    let mut media = vec!["application/json".into(), "application/xml".into()];
    media.extend(Serializers::current(ctx).media_types());
    media.extend(processors.0.iter().flat_map(|p| p.media.clone()));
    media.extend(
        accepts
            .iter()
            .filter(|a| !a.range.contains('*') && Serializers::current(ctx).supports(&a.range))
            .map(|a| a.range.clone()),
    );
    media.sort();
    media.dedup();
    let mut candidates = vec![];
    for media in media {
        if !plan
            .allowed
            .iter()
            .any(|range| matches_media(range, &media))
        {
            continue;
        }
        let Some(accept) = accepts
            .iter()
            .filter(|a| matches_media(&a.range, &media))
            .max_by_key(|a| (specificity(&a.range), std::cmp::Reverse(a.order)))
        else {
            continue;
        };
        if accept.q == 0 {
            continue;
        }
        let model = plan.selected_model(&media);
        for processor in processors.0.iter().filter(|p| p.media.contains(&media)) {
            let matched = processor.callback.try_matches(&ProcessorContext {
                request: ctx,
                model: model.value.as_ref(),
                media: &media,
                view: plan.view.as_deref(),
                owner: model,
            })?;
            if matched.model != MatchResult::NoMatch && matched.media != MatchResult::NoMatch {
                candidates.push(Candidate {
                    media: media.clone(),
                    processor: Some(processor),
                    quality: accept.q,
                    order: accept.order,
                    model: matched.model,
                    matched: matched.media,
                });
            }
        }
        if Serializers::current(ctx).supports(&media) {
            candidates.push(Candidate {
                media,
                processor: None,
                quality: accept.q,
                order: accept.order,
                model: MatchResult::DontCare,
                matched: MatchResult::Exact,
            });
        }
    }
    candidates.sort_by_key(|c| {
        (
            std::cmp::Reverse(c.quality),
            c.order,
            std::cmp::Reverse(c.model),
            std::cmp::Reverse(c.matched),
        )
    });
    Ok(candidates)
}
pub(crate) fn resolve(ctx: &Context<'_>, mut response: Response) -> Response {
    let Some(Pending(plan)) = response.extensions_mut().remove::<Pending>() else {
        return response;
    };
    match crate::pipeline::protected(crate::ErrorStage::Rendering, || render(ctx, &plan)) {
        Ok(response) => response,
        Err(error) => error.response(),
    }
}
fn render(ctx: &Context<'_>, plan: &Negotiator) -> Result<Response, RequestError> {
    let mut processors = ctx
        .environment()
        .get::<ResponseProcessors>()
        .cloned()
        .unwrap_or_default();
    if ctx.environment().get::<crate::Views>().is_some() {
        Arc::make_mut(&mut processors.0).push(Processor {
            name: "nancy.views".into(),
            media: vec!["text/html".into()],
            extensions: vec![],
            callback: Arc::new(crate::views::ViewProcessor),
        });
    }
    let accepts = accepts(ctx);
    let candidates = candidates(ctx, plan, &processors, &accepts)?;
    for candidate in &candidates {
        let model = plan.selected_model(&candidate.media);
        let selected = match candidate.processor {
            Some(processor) => processor.callback.process(&ProcessorContext {
                request: ctx,
                model: model.value.as_ref(),
                media: &candidate.media,
                view: plan.view.as_deref(),
                owner: model,
            })?,
            None => Some((model.render)(ctx, &candidate.media)?),
        };
        if let Some(mut response) = selected {
            if let Some(error) = response.extensions().get::<RequestError>() {
                return Err(error.clone());
            }
            if let Some(status) = plan.status {
                *response.status_mut() = status;
            }
            for name in plan.headers.keys() {
                response.headers_mut().remove(name);
                for value in plan.headers.get_all(name) {
                    response.headers_mut().append(name, value.clone());
                }
            }
            vary(&mut response, "Accept");
            let mappings = ctx
                .environment()
                .get::<NegotiationConfiguration>()
                .cloned()
                .unwrap_or_default()
                .mappings
                .into_iter()
                .chain(processors.0.iter().flat_map(|p| p.extensions.clone()));
            for (ext, media) in mappings {
                if media != candidate.media && candidates.iter().any(|c| c.media == media) {
                    let target = format!("{}.{}", ctx.original_uri().path(), ext);
                    if let Ok(links) =
                        crate::HttpLinks::new().add(&target, "alternate", &[("type", &media)])
                    {
                        let value = links.to_string().parse().expect("validated link metadata");
                        response.headers_mut().append(http::header::LINK, value);
                    }
                }
            }
            return Ok(response);
        }
    }
    let mut response = StatusCode::NOT_ACCEPTABLE.into_response();
    vary(&mut response, "Accept");
    Ok(response)
}
pub(crate) fn vary(response: &mut Response, name: &str) {
    if !response
        .headers()
        .get_all(http::header::VARY)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|s| s.trim().eq_ignore_ascii_case(name) || s.trim() == "*")
    {
        response.headers_mut().append(
            http::header::VARY,
            http::HeaderValue::from_str(name).unwrap(),
        );
    }
}
