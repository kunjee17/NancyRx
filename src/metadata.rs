use crate::{Nancy, RouteInfo, routing};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

/// Process-local logical route identity, shared by all optional variants and clones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RouteId(u64);
impl RouteId {
    pub fn value(self) -> u64 {
        self.0
    }
}
static NEXT_ROUTE: AtomicU64 = AtomicU64::new(1);
pub(crate) fn next_route_id() -> RouteId {
    RouteId(NEXT_ROUTE.fetch_add(1, Ordering::Relaxed))
}

#[derive(Clone, Debug, Default)]
pub struct RouteMetadata(http::Extensions);
impl RouteMetadata {
    pub fn get<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.0.get::<T>()
    }
    pub fn has<T: Send + Sync + 'static>(&self) -> bool {
        self.get::<T>().is_some()
    }
    fn insert<T: Clone + Send + Sync + 'static>(&mut self, value: T) {
        assert!(
            !self.has::<T>(),
            "duplicate route metadata type: {}",
            std::any::type_name::<T>()
        );
        self.0.insert(value);
    }
}
type Factory<T> = Arc<dyn Fn(&RouteInfo) -> T + Send + Sync>;
/// Explicit alternative to Nancy.Metadata.Modules naming conventions/scanning.
#[doc = include_str!("../docs/metadata.md")]
#[derive(Clone)]
pub struct MetadataModule<T> {
    module_identity: String,
    descriptions: HashMap<String, Factory<T>>,
}
impl<T> MetadataModule<T> {
    pub fn new(module_identity: &str) -> Self {
        crate::catalog::validate_identity(module_identity);
        Self {
            module_identity: module_identity.into(),
            descriptions: HashMap::new(),
        }
    }
    pub fn describe(
        mut self,
        route_name: &str,
        factory: impl Fn(&RouteInfo) -> T + Send + Sync + 'static,
    ) -> Self {
        crate::catalog::validate_identity(route_name);
        assert!(
            !self.descriptions.contains_key(route_name),
            "duplicate metadata description: {route_name}"
        );
        self.descriptions
            .insert(route_name.into(), Arc::new(factory));
        self
    }
    fn factory(&self, route: &RouteInfo) -> Option<&Factory<T>> {
        if route.module_identity.as_deref() != Some(self.module_identity.as_str()) {
            return None;
        }
        self.descriptions.get(route.name.as_deref()?)
    }
}
impl RouteInfo {
    /// A bounded template label, never a concrete request path or capture value.
    pub fn trace_name(&self) -> String {
        format!("{} {}", self.method, self.normalized_pattern)
    }
}
pub(crate) fn normalized_template(template: &str, config: &crate::RouteConfiguration) -> String {
    let parts: Vec<_> = crate::optional::segments(template)
        .into_iter()
        .filter(|part| !config.normalize_empty_segments || !part.is_empty())
        .collect();
    format!("/{}", parts.join("/"))
}
impl Nancy {
    fn last_route_id(&self) -> RouteId {
        let index = *self
            .own_paths
            .last()
            .expect("declare a direct route before attaching route metadata");
        self.routes.entries[index].1.description.id
    }
    /// Name the most recently declared direct route, including its optional variants.
    pub fn route_name(mut self, name: &str) -> Self {
        crate::catalog::validate_identity(name);
        let id = self.last_route_id();
        for (_, route) in &self.routes.entries {
            assert!(
                route.description.id == id
                    || !Arc::ptr_eq(&route.module_tag, &self.module_tag)
                    || route.description.name.as_deref() != Some(name),
                "duplicate route name in module: {name}"
            );
        }
        for (_, route) in &mut routing::cache_mut(&mut self.routes).entries {
            if route.description.id == id {
                Arc::make_mut(&mut route.description).name = Some(name.into());
            }
        }
        self.rebuild_matchers();
        self
    }
    pub fn route_description(mut self, description: impl Into<String>) -> Self {
        let id = self.last_route_id();
        let description = description.into();
        for (_, route) in &mut routing::cache_mut(&mut self.routes).entries {
            if route.description.id == id {
                Arc::make_mut(&mut route.description).description = Some(description.clone());
            }
        }
        self.rebuild_matchers();
        self
    }
    /// Attach typed metadata to the most recently declared direct route.
    pub fn route_metadata<T: Clone + Send + Sync + 'static>(mut self, value: T) -> Self {
        let id = self.last_route_id();
        for (_, route) in &mut routing::cache_mut(&mut self.routes).entries {
            if route.description.id == id {
                Arc::make_mut(&mut route.description)
                    .metadata
                    .insert(value.clone());
            }
        }
        self.rebuild_matchers();
        self
    }
    /// Apply after route naming/catalog composition; unmatched descriptions are ignored.
    pub fn metadata_module<T: Clone + Send + Sync + 'static>(
        mut self,
        module: MetadataModule<T>,
    ) -> Self {
        for (_, route) in &self.routes.entries {
            if module.factory(&route.description).is_some() {
                assert!(
                    !route.description.metadata.has::<T>(),
                    "duplicate route metadata type: {}",
                    std::any::type_name::<T>()
                );
            }
        }
        let mut values = HashMap::new();
        for (_, route) in &self.routes.entries {
            if let Some(factory) = module.factory(&route.description) {
                values
                    .entry(route.description.id)
                    .or_insert_with(|| factory(&route.description));
            }
        }
        for (_, route) in &mut routing::cache_mut(&mut self.routes).entries {
            if let Some(value) = values.get(&route.description.id) {
                Arc::make_mut(&mut route.description)
                    .metadata
                    .insert(value.clone());
            }
        }
        self.rebuild_matchers();
        self
    }
    pub fn route_by_name(&self, module_identity: &str, name: &str) -> Option<&RouteInfo> {
        self.routes
            .entries
            .iter()
            .map(|(_, route)| route.description.as_ref())
            .find(|route| {
                route.module_identity.as_deref() == Some(module_identity)
                    && route.name.as_deref() == Some(name)
            })
    }
    pub fn route_by_id(&self, id: RouteId) -> Option<&RouteInfo> {
        self.routes
            .entries
            .iter()
            .map(|(_, route)| route.description.as_ref())
            .find(|route| route.id == id)
    }
}
pub(crate) fn unique_descriptions(descriptions: &mut Vec<&RouteInfo>) {
    let mut seen = HashSet::new();
    descriptions.retain(|route| seen.insert(route.id));
}

pub(crate) fn unresolved(method: crate::Method) -> RouteInfo {
    RouteInfo {
        id: RouteId(0),
        name: None,
        description: None,
        metadata: RouteMetadata::default(),
        normalized_pattern: String::new(),
        method,
        pattern: String::new(),
        module_prefix: "/".into(),
        module_identity: None,
    }
}
