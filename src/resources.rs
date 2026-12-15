use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceError(pub String);
impl std::fmt::Display for ResourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ResourceError {}
pub trait RootPathProvider {
    fn root_path(&self) -> Result<PathBuf, ResourceError>;
}
pub struct ExecutableRoot;
impl RootPathProvider for ExecutableRoot {
    fn root_path(&self) -> Result<PathBuf, ResourceError> {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .ok_or_else(|| ResourceError("executable root unavailable".into()))
    }
}
#[doc = include_str!("../docs/resources.md")]
#[derive(Clone)]
pub struct RootPath {
    path: Arc<PathBuf>,
    directory: Arc<Dir>,
}
impl crate::ComponentConfiguration for RootPath {}
impl RootPath {
    pub fn new(path: impl AsRef<Path>) -> Result<Self, ResourceError> {
        if !path.as_ref().is_absolute() {
            return Err(ResourceError("application root must be absolute".into()));
        }
        let path = path
            .as_ref()
            .canonicalize()
            .map_err(|_| ResourceError("application root unavailable".into()))?;
        let directory = Dir::open_ambient_dir(&path, cap_std::ambient_authority())
            .map_err(|_| ResourceError("application root unavailable".into()))?;
        Ok(Self {
            path: Arc::new(path),
            directory: Arc::new(directory),
        })
    }
    pub fn from_provider(provider: &impl RootPathProvider) -> Result<Self, ResourceError> {
        Self::new(provider.root_path()?)
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn open(&self, relative: &str) -> std::io::Result<std::fs::File> {
        let (directory, name) = self.parent(relative)?;
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        let file = directory.open_with(name, &options)?;
        if !file.metadata()?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "not a resource file",
            ));
        }
        Ok(file.into_std())
    }
    pub fn create_new(&self, relative: &str) -> std::io::Result<std::fs::File> {
        let (directory, name) = self.parent(relative)?;
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No);
        directory
            .open_with(name, &options)
            .map(|file| file.into_std())
    }
    fn parent<'a>(&self, relative: &'a str) -> std::io::Result<(Dir, &'a str)> {
        validate_relative(relative).map_err(invalid_path)?;
        let (parent, name) = relative.rsplit_once('/').unwrap_or(("", relative));
        Ok((self.directory(parent)?, name))
    }
    pub(crate) fn directory(&self, relative: &str) -> std::io::Result<Dir> {
        let mut directory = self.directory.try_clone()?;
        if relative.is_empty() {
            return Ok(directory);
        }
        validate_relative(relative).map_err(invalid_path)?;
        for segment in relative.split('/') {
            directory = directory.open_dir_nofollow(segment)?;
        }
        Ok(directory)
    }
    pub fn subdirectory(&self, relative: &str) -> Result<Self, ResourceError> {
        validate_relative(relative)?;
        let directory = self
            .directory(relative)
            .map_err(|_| ResourceError("resource directory unavailable".into()))?;
        Ok(Self {
            path: Arc::new(self.path.join(relative)),
            directory: Arc::new(directory),
        })
    }
}
fn invalid_path(_: ResourceError) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "invalid relative resource path",
    )
}
pub(crate) fn validate_relative(path: &str) -> Result<(), ResourceError> {
    if path.is_empty()
        || path.len() > 4096
        || path
            .bytes()
            .any(|b| b.is_ascii_control() || b == b'\\' || b == b':' || b == b'%')
        || path
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(ResourceError("invalid relative resource path".into()));
    }
    Ok(())
}
pub struct RootedViews {
    directory: Arc<Dir>,
    config: crate::DirectoryViews,
}
impl crate::DirectoryViews {
    pub fn rooted(root: &RootPath, relative: &str) -> Result<RootedViews, ResourceError> {
        validate_relative(relative)?;
        let directory = root
            .directory(relative)
            .map_err(|_| ResourceError("view directory unavailable".into()))?;
        Ok(RootedViews {
            directory: Arc::new(directory),
            config: Self::new(root.path.join(relative)),
        })
    }
}
impl crate::ViewSourceProvider for RootedViews {
    fn sources(&self) -> Result<Vec<crate::ViewSource>, crate::ViewRegistrationError> {
        crate::view_sources::directory_sources(&self.config, &self.directory)
    }
}
