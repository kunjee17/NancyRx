use crate::Nancy;

/// Explicit registration replaces assembly scanning. Factories run at registration.
/// Replacement preserves a module's position in the catalog.
#[doc = include_str!("../docs/modules.md")]
#[derive(Clone, Default)]
pub struct ModuleCatalog {
    modules: Vec<(String, Nancy)>,
}
impl ModuleCatalog {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register(mut self, id: &str, factory: impl FnOnce() -> Nancy) -> Self {
        validate_identity(id);
        assert!(
            !self.modules.iter().any(|(key, _)| key == id),
            "duplicate module identity: {id}; use replace"
        );
        self.modules.push((id.into(), factory().named(id)));
        self
    }
    pub fn replace(mut self, id: &str, factory: impl FnOnce() -> Nancy) -> Self {
        let position = self
            .modules
            .iter()
            .position(|(key, _)| key == id)
            .unwrap_or_else(|| panic!("unknown module identity: {id}"));
        self.modules[position].1 = factory().named(id);
        self
    }
    pub fn identities(&self) -> impl Iterator<Item = &str> {
        self.modules.iter().map(|(id, _)| id.as_str())
    }
    pub fn build(self) -> Nancy {
        self.modules
            .into_iter()
            .fold(Nancy::new("/"), |app, (_, module)| app.include(module))
    }
}
pub(crate) fn validate_identity(id: &str) {
    assert!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        "invalid module identity: {id:?}; use letters, digits, dot, underscore or hyphen"
    );
}
