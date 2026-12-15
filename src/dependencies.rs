use crate::{Context, Nancy, RequestInfo};
use std::{
    any::{Any, TypeId, type_name},
    cell::RefCell,
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock},
};
pub type DependencyValue = Arc<dyn Any + Send + Sync>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyError(pub String);
impl std::fmt::Display for DependencyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for DependencyError {}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependencyLifetime {
    Singleton,
    Request,
    Transient,
}
type Factory =
    Arc<dyn Fn(&DependencyScope) -> Result<DependencyValue, DependencyError> + Send + Sync>;
struct Registration {
    lifetime: DependencyLifetime,
    factory: Factory,
}
type Cell = Arc<OnceLock<Result<DependencyValue, DependencyError>>>;
#[derive(Default)]
struct Cache {
    cells: Mutex<HashMap<TypeId, Cell>>,
    created: Mutex<Vec<TypeId>>,
}
impl Cache {
    fn cached(&self, id: TypeId) -> Option<Result<DependencyValue, DependencyError>> {
        let cell = self.cells.lock().unwrap().get(&id)?.clone();
        cell.get().cloned()
    }
    fn resolve(
        &self,
        id: TypeId,
        factory: impl FnOnce() -> Result<DependencyValue, DependencyError>,
    ) -> Result<DependencyValue, DependencyError> {
        let cell = self.cells.lock().unwrap().entry(id).or_default().clone();
        cell.get_or_init(|| {
            let result = factory();
            if result.is_ok() {
                self.created.lock().unwrap().push(id);
            }
            result
        })
        .clone()
    }
}
impl Drop for Cache {
    fn drop(&mut self) {
        let cells = self.cells.get_mut().unwrap();
        while let Some(id) = self.created.get_mut().unwrap().pop() {
            cells.remove(&id);
        }
    }
}
pub trait DependencyResolver: Send + Sync {
    fn resolve(
        &self,
        type_id: TypeId,
        scope: &DependencyScope,
    ) -> Result<Option<DependencyValue>, DependencyError>;
}
#[derive(Default)]
pub struct DependencyBuilder {
    registrations: HashMap<TypeId, Registration>,
    resolvers: Vec<Arc<dyn DependencyResolver>>,
}
impl DependencyBuilder {
    fn register<T: Send + Sync + 'static>(
        mut self,
        lifetime: DependencyLifetime,
        factory: impl Fn(&DependencyScope) -> Result<T, DependencyError> + Send + Sync + 'static,
    ) -> Result<Self, DependencyError> {
        let id = TypeId::of::<T>();
        if self.registrations.contains_key(&id) {
            return Err(DependencyError(format!(
                "duplicate dependency: {}",
                type_name::<T>()
            )));
        }
        self.registrations.insert(
            id,
            Registration {
                lifetime,
                factory: Arc::new(move |scope| Ok(Arc::new(factory(scope)?))),
            },
        );
        Ok(self)
    }
    pub fn singleton<T: Send + Sync + 'static>(
        self,
        factory: impl Fn(&DependencyScope) -> Result<T, DependencyError> + Send + Sync + 'static,
    ) -> Result<Self, DependencyError> {
        self.register(DependencyLifetime::Singleton, factory)
    }
    pub fn scoped<T: Send + Sync + 'static>(
        self,
        factory: impl Fn(&DependencyScope) -> Result<T, DependencyError> + Send + Sync + 'static,
    ) -> Result<Self, DependencyError> {
        self.register(DependencyLifetime::Request, factory)
    }
    pub fn transient<T: Send + Sync + 'static>(
        self,
        factory: impl Fn(&DependencyScope) -> Result<T, DependencyError> + Send + Sync + 'static,
    ) -> Result<Self, DependencyError> {
        self.register(DependencyLifetime::Transient, factory)
    }
    pub fn value<T: Send + Sync + 'static>(
        mut self,
        value: Arc<T>,
    ) -> Result<Self, DependencyError> {
        let id = TypeId::of::<T>();
        if self.registrations.contains_key(&id) {
            return Err(DependencyError(format!(
                "duplicate dependency: {}",
                type_name::<T>()
            )));
        }
        self.registrations.insert(
            id,
            Registration {
                lifetime: DependencyLifetime::Singleton,
                factory: Arc::new(move |_| Ok(value.clone())),
            },
        );
        Ok(self)
    }
    pub fn replace_value<T: Send + Sync + 'static>(
        mut self,
        value: Arc<T>,
    ) -> Result<Self, DependencyError> {
        let id = TypeId::of::<T>();
        if self.registrations.remove(&id).is_none() {
            return Err(DependencyError(format!(
                "missing dependency: {}",
                type_name::<T>()
            )));
        }
        self.value(value)
    }
    pub fn resolver(mut self, resolver: impl DependencyResolver + 'static) -> Self {
        self.resolvers.push(Arc::new(resolver));
        self
    }
    pub fn build(self) -> Dependencies {
        Dependencies(Arc::new(Registry {
            registrations: self.registrations,
            resolvers: self.resolvers,
            singletons: Cache::default(),
            gate: Mutex::new(()),
        }))
    }
}
struct Registry {
    registrations: HashMap<TypeId, Registration>,
    resolvers: Vec<Arc<dyn DependencyResolver>>,
    singletons: Cache,
    gate: Mutex<()>,
}
#[doc = include_str!("../docs/dependencies.md")]
#[derive(Clone)]
pub struct Dependencies(Arc<Registry>);
impl Default for Dependencies {
    fn default() -> Self {
        Self::builder().build()
    }
}
impl Dependencies {
    pub fn builder() -> DependencyBuilder {
        DependencyBuilder::default()
    }
    pub fn scope(&self) -> DependencyScope {
        self.request_scope(http::Extensions::new())
    }
    fn request_scope(&self, overrides: http::Extensions) -> DependencyScope {
        DependencyScope(Arc::new(Scope {
            dependencies: self.clone(),
            requests: Cache::default(),
            overrides,
        }))
    }
}
struct Scope {
    dependencies: Dependencies,
    requests: Cache,
    overrides: http::Extensions,
}
#[derive(Clone)]
pub struct DependencyScope(Arc<Scope>);
#[derive(Clone, Copy)]
struct Active {
    registry: usize,
    scope: usize,
    id: TypeId,
    lifetime: DependencyLifetime,
}
thread_local! {static ACTIVE:RefCell<Vec<Active>>=const{RefCell::new(Vec::new())};static HELD:RefCell<Vec<usize>>=const{RefCell::new(Vec::new())};}
struct Frame;
impl Frame {
    fn enter(key: Active) -> Result<Self, DependencyError> {
        ACTIVE.with(|stack| {
            let mut stack = stack.borrow_mut();
            if stack.len() >= 64
                || stack.iter().any(|a| {
                    a.registry == key.registry
                        && a.id == key.id
                        && (key.lifetime == DependencyLifetime::Singleton || a.scope == key.scope)
                })
            {
                return Err(DependencyError(
                    "cyclic or excessive dependency resolution".into(),
                ));
            }
            if key.lifetime == DependencyLifetime::Request
                && stack.iter().any(|a| {
                    a.registry == key.registry && a.lifetime == DependencyLifetime::Singleton
                })
            {
                return Err(DependencyError(
                    "singleton cannot capture request-scoped state".into(),
                ));
            }
            stack.push(key);
            Ok(Self)
        })
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        ACTIVE.with(|s| {
            s.borrow_mut().pop();
        });
    }
}
struct Gate<'a> {
    guard: Option<MutexGuard<'a, ()>>,
}
impl Drop for Gate<'_> {
    fn drop(&mut self) {
        if self.guard.is_some() {
            HELD.with(|s| {
                s.borrow_mut().pop();
            });
        }
    }
}
impl DependencyScope {
    pub fn get<T: Send + Sync + 'static>(&self) -> Result<Arc<T>, DependencyError> {
        let registry = &self.0.dependencies.0;
        let key = Arc::as_ptr(registry) as usize;
        let id = TypeId::of::<T>();
        if let Some(value) = self.0.overrides.get::<Arc<T>>() {
            if ACTIVE.with(|s| {
                s.borrow()
                    .iter()
                    .any(|a| a.registry == key && a.lifetime == DependencyLifetime::Singleton)
            }) {
                return Err(DependencyError(
                    "singleton cannot capture request override".into(),
                ));
            }
            return Ok(value.clone());
        }
        let registration = registry.registrations.get(&id);
        let lifetime = registration
            .map(|r| r.lifetime)
            .unwrap_or(DependencyLifetime::Transient);
        let _frame = Frame::enter(Active {
            registry: key,
            scope: Arc::as_ptr(&self.0) as usize,
            id,
            lifetime,
        })?;
        let value = if let Some(registration) = registration {
            match lifetime {
                DependencyLifetime::Transient => (registration.factory)(self),
                DependencyLifetime::Request => {
                    self.0.requests.resolve(id, || (registration.factory)(self))
                }
                DependencyLifetime::Singleton => {
                    if let Some(value) = registry.singletons.cached(id) {
                        return value.and_then(|v| {
                            v.downcast().map_err(|_| {
                                DependencyError("incorrect cached dependency type".into())
                            })
                        });
                    }
                    let held = HELD.with(|s| s.borrow().contains(&key));
                    let guard = if held {
                        None
                    } else {
                        Some(registry.gate.lock().unwrap_or_else(|e| e.into_inner()))
                    };
                    if guard.is_some() {
                        HELD.with(|s| s.borrow_mut().push(key));
                    }
                    let _gate = Gate { guard };
                    registry
                        .singletons
                        .resolve(id, || (registration.factory)(self))
                }
            }
        } else {
            let mut found = None;
            for resolver in &registry.resolvers {
                if let Some(value) = resolver.resolve(id, self)? {
                    found = Some(value);
                    break;
                }
            }
            found
                .ok_or_else(|| DependencyError(format!("missing dependency: {}", type_name::<T>())))
        }?;
        value.downcast().map_err(|_| {
            DependencyError(format!(
                "resolver returned incorrect type for {}",
                type_name::<T>()
            ))
        })
    }
}
#[derive(Clone)]
pub(crate) struct RequestDependencies(pub DependencyScope);
pub(crate) fn attach<B>(app: &Nancy, request: &mut http::Request<B>) {
    let same = request
        .extensions()
        .get::<RequestDependencies>()
        .is_some_and(|scope| Arc::ptr_eq(&scope.0.0.dependencies.0, &app.dependencies.0));
    if !same {
        let mut overrides = request.extensions().clone();
        overrides.remove::<RequestDependencies>();
        let scope = app.dependencies.request_scope(overrides);
        request.extensions_mut().insert(RequestDependencies(scope));
    }
}
impl Nancy {
    pub fn dependencies(mut self, dependencies: Dependencies) -> Self {
        self.dependencies = dependencies;
        self
    }
}
impl Context<'_> {
    pub fn resolve<T: Send + Sync + 'static>(&self) -> Result<Arc<T>, DependencyError> {
        self.upstream
            .get::<RequestDependencies>()
            .ok_or_else(|| DependencyError("missing request scope".into()))?
            .0
            .get()
    }
}
impl RequestInfo {
    pub fn resolve<T: Send + Sync + 'static>(&self) -> Result<Arc<T>, DependencyError> {
        self.extension::<RequestDependencies>()
            .ok_or_else(|| DependencyError("missing request scope".into()))?
            .0
            .get()
    }
}
