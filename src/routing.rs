use crate::{Context, Method, Nancy, Parameters, RouteCache, RouteInfo, pattern::Pattern};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[doc = include_str!("../docs/routing-configuration.md")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteConfiguration {
    pub case_sensitive: bool,
    pub normalize_empty_segments: bool,
    pub application_base: String,
    pub explicit_head_routing: bool,
    pub disable_method_not_allowed_responses: bool,
}
impl Default for RouteConfiguration {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            normalize_empty_segments: true,
            application_base: String::new(),
            explicit_head_routing: false,
            disable_method_not_allowed_responses: false,
        }
    }
}
impl RouteConfiguration {
    /// Preserve significant empty segments and literal case, for strict applications.
    pub fn strict() -> Self {
        Self {
            case_sensitive: true,
            normalize_empty_segments: false,
            ..Self::default()
        }
    }
    fn validate(mut self) -> Self {
        crate::Url::new(&self.application_base).expect("invalid application base");
        self.application_base = self.application_base.trim_end_matches('/').into();
        self
    }
    pub(crate) fn strip_base<'a>(&self, path: &'a str) -> Option<&'a str> {
        let rest = path.strip_prefix(&self.application_base)?;
        if rest.is_empty() {
            Some("/")
        } else {
            rest.starts_with('/').then_some(rest)
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutingError(pub String);
impl std::fmt::Display for RoutingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for RoutingError {}

pub struct MatchInput<'a> {
    pub raw_path: &'a str,
    pub segments: &'a [String],
}
pub trait RouteMatcher: Send + Sync {
    fn capture(&self, input: &MatchInput<'_>) -> Option<Parameters>;
}
pub trait RouteMatcherFactory: Send + Sync {
    /// Called at startup, with a configured default matcher available for delegation.
    fn compile(
        &self,
        route: &RouteInfo,
        expanded_pattern: &str,
        config: &RouteConfiguration,
        default: Arc<dyn RouteMatcher>,
    ) -> Result<Arc<dyn RouteMatcher>, RoutingError>;
}
pub struct ResolveRequest<'a> {
    pub method: &'a Method,
    pub effective_method: &'a Method,
    pub uri: &'a http::Uri,
    pub headers: &'a http::HeaderMap,
}
pub struct RouteCandidate<'a> {
    pub route: &'a RouteInfo,
    pub params: &'a Parameters,
    pub score: (usize, usize),
}
pub trait RouteResolver: Send + Sync {
    /// Return candidate slice positions in desired order; omission filters a candidate.
    fn resolve(
        &self,
        request: &ResolveRequest<'_>,
        candidates: &[RouteCandidate<'_>],
    ) -> Result<Vec<usize>, RoutingError>;
}
struct DefaultMatcher(Pattern);
impl RouteMatcher for DefaultMatcher {
    fn capture(&self, input: &MatchInput<'_>) -> Option<Parameters> {
        self.0.capture(input.segments)
    }
}
pub(crate) fn compile_custom(
    factory: &Option<Arc<dyn RouteMatcherFactory>>,
    pattern: &Pattern,
    route: &RouteInfo,
    config: &RouteConfiguration,
) -> Option<Arc<dyn RouteMatcher>> {
    factory.as_ref().map(|factory| {
        factory
            .compile(
                route,
                &pattern.template,
                config,
                Arc::new(DefaultMatcher(pattern.clone())),
            )
            .unwrap_or_else(|error| panic!("custom matcher compilation: {error}"))
    })
}
static NEXT_CACHE: AtomicU64 = AtomicU64::new(1);
pub(crate) fn next_cache_id() -> u64 {
    NEXT_CACHE.fetch_add(1, Ordering::Relaxed)
}
pub(crate) fn cache_mut(cache: &mut Arc<RouteCache>) -> &mut RouteCache {
    let cache = Arc::make_mut(cache);
    cache.id = next_cache_id();
    cache
}
impl RouteCache {
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn descriptions(&self) -> Vec<&RouteInfo> {
        let mut descriptions: Vec<_> = self
            .entries
            .iter()
            .map(|(_, r)| r.description.as_ref())
            .collect();
        descriptions.sort_by(|a, b| {
            a.pattern
                .cmp(&b.pattern)
                .then_with(|| a.method.as_str().cmp(b.method.as_str()))
        });
        crate::metadata::unique_descriptions(&mut descriptions);
        descriptions
    }
}
impl Default for RouteCache {
    fn default() -> Self {
        Self {
            id: next_cache_id(),
            entries: Vec::new(),
            custom: Vec::new(),
        }
    }
}

impl Nancy {
    pub fn routing_config(mut self, config: RouteConfiguration) -> Self {
        self.configuration = Arc::new(config.validate());
        self.environment = Arc::new(
            self.environment
                .updated(self.configuration.as_ref().clone()),
        );
        let cache = cache_mut(&mut self.routes);
        for (pattern, route) in &mut cache.entries {
            pattern.configure(&self.configuration);
            Arc::make_mut(&mut route.description).normalized_pattern =
                crate::metadata::normalized_template(
                    &route.description.pattern,
                    &self.configuration,
                );
        }
        for (index, (pattern, route)) in cache.entries.iter().enumerate() {
            for (other, candidate) in &cache.entries[index + 1..] {
                if route.description.method == candidate.description.method
                    && route.condition.is_none()
                    && candidate.condition.is_none()
                {
                    assert!(
                        pattern.shape != other.shape,
                        "routing configuration makes routes ambiguous: {} and {}",
                        pattern.template,
                        other.template
                    );
                }
            }
        }
        self.rebuild_matchers();
        self
    }
    pub fn routing_configuration(&self) -> &RouteConfiguration {
        &self.configuration
    }
    pub fn route_cache(&self) -> Arc<RouteCache> {
        Arc::clone(&self.routes)
    }
    pub fn matcher(mut self, factory: impl RouteMatcherFactory + 'static) -> Self {
        self.matcher = Some(Arc::new(factory));
        self.rebuild_matchers();
        self
    }
    pub fn resolver(mut self, resolver: impl RouteResolver + 'static) -> Self {
        self.resolver = Some(Arc::new(resolver));
        cache_mut(&mut self.routes);
        self
    }
    pub(crate) fn rebuild_matchers(&mut self) {
        let custom = self
            .routes
            .entries
            .iter()
            .map(|(pattern, route)| {
                compile_custom(
                    &self.matcher,
                    pattern,
                    &route.description,
                    &self.configuration,
                )
            })
            .collect();
        cache_mut(&mut self.routes).custom = custom;
    }
}
impl Context<'_> {
    pub fn application_base(&self) -> &str {
        &self.application_base
    }
    pub fn expand_path(&self, path: &str) -> String {
        crate::Url::new(&self.application_base)
            .unwrap()
            .expand(path)
    }
}
