use crate::{ViewRegistrationError, ViewSource, ViewSourceProvider};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct EmbeddedViews(pub &'static [(&'static str, &'static str)]);
impl ViewSourceProvider for EmbeddedViews {
    fn sources(&self) -> Result<Vec<ViewSource>, ViewRegistrationError> {
        Ok(self
            .0
            .iter()
            .map(|(name, source)| ViewSource {
                name: (*name).into(),
                source: Arc::from(*source),
            })
            .collect())
    }
}
pub struct DirectoryViews {
    pub root: PathBuf,
    pub extensions: Vec<String>,
    pub max_files: usize,
    pub max_bytes: usize,
}
impl DirectoryViews {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            extensions: [
                "sshtml", "html", "htm", "md", "markdown", "liquid", "mustache", "cshtml",
                "vbhtml", "spark", "shade", "jinja",
            ]
            .map(String::from)
            .into(),
            max_files: 4096,
            max_bytes: 16 * 1024 * 1024,
        }
    }
}
impl ViewSourceProvider for DirectoryViews {
    fn sources(&self) -> Result<Vec<ViewSource>, ViewRegistrationError> {
        let root = cap_std::fs::Dir::open_ambient_dir(&self.root, cap_std::ambient_authority())
            .map_err(|_| ViewRegistrationError("view root unavailable".into()))?;
        directory_sources(self, &root)
    }
}
pub(crate) fn directory_sources(
    config: &DirectoryViews,
    root: &cap_std::fs::Dir,
) -> Result<Vec<ViewSource>, ViewRegistrationError> {
    let mut output = vec![];
    let mut total = 0;
    walk(config, root, Path::new(""), 0, &mut output, &mut total)?;
    output.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(output)
}
fn walk(
    config: &DirectoryViews,
    directory: &cap_std::fs::Dir,
    relative: &Path,
    depth: usize,
    output: &mut Vec<ViewSource>,
    total: &mut usize,
) -> Result<(), ViewRegistrationError> {
    if depth > 32 || config.max_files == 0 || config.max_bytes == 0 {
        return Err(ViewRegistrationError(
            "invalid or excessive view tree".into(),
        ));
    }
    for entry in directory
        .entries()
        .map_err(|_| ViewRegistrationError("view directory unavailable".into()))?
    {
        let filename = entry
            .map_err(|_| ViewRegistrationError("invalid view entry".into()))?
            .file_name();
        let path = relative.join(&filename);
        let metadata = directory
            .symlink_metadata(&filename)
            .map_err(|_| ViewRegistrationError("view metadata unavailable".into()))?;
        if metadata.file_type().is_symlink() {
            return Err(ViewRegistrationError(
                "view source symlinks are not permitted".into(),
            ));
        }
        if metadata.is_dir() {
            let child = directory
                .open_dir(&filename)
                .map_err(|_| ViewRegistrationError("view directory unavailable".into()))?;
            walk(config, &child, &path, depth + 1, output, total)?;
            continue;
        }
        if !metadata.is_file()
            || !path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                config
                    .extensions
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(e))
            })
        {
            continue;
        }
        if output.len() >= config.max_files
            || metadata.len() > config.max_bytes.saturating_sub(*total) as u64
        {
            return Err(ViewRegistrationError("view source limit exceeded".into()));
        }
        use std::io::Read;
        let mut source = String::new();
        directory
            .open(&filename)
            .map_err(|_| ViewRegistrationError("view source unavailable".into()))?
            .take((config.max_bytes.saturating_sub(*total) as u64).saturating_add(1))
            .read_to_string(&mut source)
            .map_err(|_| ViewRegistrationError("invalid UTF-8 view source".into()))?;
        *total = total.saturating_add(source.len());
        if *total > config.max_bytes {
            return Err(ViewRegistrationError("view source limit exceeded".into()));
        }
        let name = path
            .to_str()
            .ok_or_else(|| ViewRegistrationError("invalid logical source name".into()))?
            .replace(std::path::MAIN_SEPARATOR, "/");
        output.push(ViewSource {
            name,
            source: Arc::from(source),
        });
    }
    Ok(())
}
