use nancyrx::{ModuleCatalog, Nancy};

/// A reusable extension exported by a separately compiled dependency crate.
pub fn install(catalog: ModuleCatalog) -> ModuleCatalog {
    catalog.register("external.health", || {
        Nancy::new("/shared").get("/health", || "external ready")
    })
}
