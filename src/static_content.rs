use crate::{
    Body, CachePolicy, ComponentConfiguration, Context, Method, Nancy, RequestError, ResourceError,
    Response, RootPath, StatusCode,
};
use hyper::body::Bytes;
use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::Arc,
    time::UNIX_EPOCH,
};

#[derive(Clone)]
pub enum Favicon {
    Auto,
    Disabled,
    Bytes(Bytes, String),
    Resource(String),
}
#[derive(Clone)]
struct Asset {
    bytes: Bytes,
    media: String,
}
#[derive(Clone)]
enum Mapping {
    Directory {
        url: String,
        directory: String,
        extensions: Vec<String>,
    },
    File {
        url: String,
        file: String,
    },
    Embedded {
        url: String,
        assets: Arc<BTreeMap<String, Asset>>,
    },
}
type Convention = Arc<dyn Fn(&Context<'_>) -> Result<Option<Response>, RequestError> + Send + Sync>;
#[derive(Clone)]
pub struct StaticContent {
    root: Option<RootPath>,
    mappings: Arc<Vec<Mapping>>,
    conventions: Arc<Vec<(String, Convention)>>,
    favicon: Favicon,
    icon: Option<Asset>,
    cache_control: String,
}
impl ComponentConfiguration for StaticContent {}
impl StaticContent {
    pub fn new(root: RootPath) -> Self {
        let mut result = Self::empty();
        result.root = Some(root);
        result.mappings = Arc::new(vec![Mapping::Directory {
            url: "/Content".into(),
            directory: "Content".into(),
            extensions: vec![],
        }]);
        result
    }
    pub fn empty() -> Self {
        Self {
            root: None,
            mappings: Arc::new(vec![]),
            conventions: Arc::new(vec![]),
            favicon: Favicon::Auto,
            icon: None,
            cache_control: "public, max-age=0, must-revalidate".into(),
        }
    }
    pub fn clear_mappings(mut self) -> Self {
        self.mappings = Arc::new(vec![]);
        self
    }
    pub fn favicon(mut self, policy: Favicon) -> Self {
        self.favicon = policy;
        self
    }
    pub fn cache_control(mut self, value: &str) -> Result<Self, ResourceError> {
        CachePolicy::new()
            .cache_control(value)
            .map_err(|_| ResourceError("invalid static cache policy".into()))?;
        self.cache_control = value.into();
        Ok(self)
    }
    fn check_url(&self, value: &str) -> Result<String, ResourceError> {
        let url = url_path(value)?;
        if self
            .mappings
            .iter()
            .any(|mapping| mapping.url().eq_ignore_ascii_case(&url))
        {
            return Err(ResourceError("duplicate static mapping".into()));
        }
        Ok(url)
    }
    pub fn directory(
        mut self,
        url: &str,
        directory: &str,
        extensions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, ResourceError> {
        let url = self.check_url(url)?;
        crate::resources::validate_relative(directory)?;
        if self.root.is_none() {
            return Err(ResourceError(
                "directory mappings require an application root".into(),
            ));
        }
        let extensions = extensions
            .into_iter()
            .map(|e| e.into().trim_start_matches('.').to_ascii_lowercase())
            .collect::<Vec<_>>();
        if extensions
            .iter()
            .any(|e| !e.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err(ResourceError("invalid static extension".into()));
        }
        Arc::make_mut(&mut self.mappings).push(Mapping::Directory {
            url,
            directory: directory.into(),
            extensions,
        });
        Ok(self)
    }
    pub fn file(mut self, url: &str, file: &str) -> Result<Self, ResourceError> {
        let url = self.check_url(url)?;
        crate::resources::validate_relative(file)?;
        if self.root.is_none() {
            return Err(ResourceError(
                "file mappings require an application root".into(),
            ));
        }
        Arc::make_mut(&mut self.mappings).push(Mapping::File {
            url,
            file: file.into(),
        });
        Ok(self)
    }
    pub fn embedded(
        mut self,
        url: &str,
        assets: impl IntoIterator<Item = (String, Bytes)>,
    ) -> Result<Self, ResourceError> {
        let url = self.check_url(url)?;
        let mut stored = BTreeMap::new();
        for (name, bytes) in assets {
            crate::resources::validate_relative(&name)?;
            let media = media_type(&name);
            if stored.insert(name, Asset { bytes, media }).is_some() {
                return Err(ResourceError("duplicate embedded resource".into()));
            }
        }
        Arc::make_mut(&mut self.mappings).push(Mapping::Embedded {
            url,
            assets: Arc::new(stored),
        });
        Ok(self)
    }
    pub fn convention(
        mut self,
        name: &str,
        callback: impl Fn(&Context<'_>) -> Result<Option<Response>, RequestError>
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, ResourceError> {
        if name.is_empty() || self.conventions.iter().any(|(n, _)| n == name) {
            return Err(ResourceError("duplicate or empty static convention".into()));
        }
        Arc::make_mut(&mut self.conventions).push((name.into(), Arc::new(callback)));
        Ok(self)
    }
    fn initialize(mut self) -> Result<Self, ResourceError> {
        self.icon = match &self.favicon {
            Favicon::Disabled => None,
            Favicon::Bytes(bytes, media) => {
                validate_media(media)?;
                if bytes.len() > 65536 {
                    return Err(ResourceError("favicon limit exceeded".into()));
                }
                Some(Asset {
                    bytes: bytes.clone(),
                    media: media.clone(),
                })
            }
            Favicon::Resource(path) => Some(self.read_icon(path)?),
            Favicon::Auto => self.discover_icon()?.or_else(|| Some(default_icon())),
        };
        Ok(self)
    }
    fn read_icon(&self, path: &str) -> Result<Asset, ResourceError> {
        use std::io::Read;
        let file = self
            .root
            .as_ref()
            .ok_or_else(|| ResourceError("favicon resource requires an application root".into()))?
            .open(path)
            .map_err(|_| ResourceError("favicon resource unavailable".into()))?;
        let mut bytes = vec![];
        file.take(65537)
            .read_to_end(&mut bytes)
            .map_err(|_| ResourceError("favicon resource unavailable".into()))?;
        if bytes.len() > 65536 {
            return Err(ResourceError("favicon limit exceeded".into()));
        }
        Ok(Asset {
            bytes: Bytes::from(bytes),
            media: media_type(path),
        })
    }
    fn discover_icon(&self) -> Result<Option<Asset>, ResourceError> {
        if let Some(root) = &self.root {
            for path in ["favicon.ico", "favicon.png"] {
                if root.open(path).is_ok() {
                    return self.read_icon(path).map(Some);
                }
            }
        }
        let mut found = vec![];
        for mapping in self.mappings.iter() {
            if let Mapping::Embedded { assets, .. } = mapping {
                for (name, asset) in assets.iter() {
                    if matches!(name.rsplit('/').next(), Some("favicon.ico" | "favicon.png")) {
                        found.push(asset.clone());
                    }
                }
            }
        }
        if found.len() > 1 {
            return Err(ResourceError(
                "ambiguous embedded favicon; select an explicit icon".into(),
            ));
        }
        Ok(found.pop())
    }
    pub(crate) fn favicon_response(
        &self,
        ctx: &Context<'_>,
    ) -> Result<Option<Response>, RequestError> {
        if !matches!(*ctx.method(), Method::GET | Method::HEAD)
            || !ctx.path().eq_ignore_ascii_case(&format!(
                "{}/favicon.ico",
                ctx.application_base.trim_end_matches('/')
            ))
        {
            return Ok(None);
        }
        self.icon
            .as_ref()
            .map(|asset| asset.response(ctx, "public, max-age=604800, must-revalidate"))
            .transpose()
    }
    pub(crate) async fn respond(
        &self,
        ctx: &Context<'_>,
    ) -> Result<Option<Response>, RequestError> {
        if !matches!(*ctx.method(), Method::GET | Method::HEAD) {
            return Ok(None);
        }
        for (_, convention) in self.conventions.iter() {
            if let Some(response) =
                crate::pipeline::protected(crate::ErrorStage::Before, || convention(ctx))?
            {
                return Ok(Some(response));
            }
        }
        let path = request_path(ctx)?;
        for mapping in self.mappings.iter() {
            match mapping {
                Mapping::Embedded { url, assets } => {
                    if let Some(suffix) = suffix(&path, url) {
                        validate_suffix(suffix)?;
                        if let Some(asset) = assets.get(suffix) {
                            return asset.response(ctx, &self.cache_control).map(Some);
                        }
                    }
                }
                Mapping::Directory {
                    url,
                    directory,
                    extensions,
                } => {
                    if let Some(suffix) = suffix(&path, url) {
                        validate_suffix(suffix)?;
                        let extension = suffix.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
                        if (extensions.is_empty()
                            || extensions.iter().any(|e| e.eq_ignore_ascii_case(extension)))
                            && let Some(response) = self
                                .file_response(ctx, &format!("{directory}/{suffix}"))
                                .await?
                        {
                            return Ok(Some(response));
                        }
                    }
                }
                Mapping::File { url, file } => {
                    if path.eq_ignore_ascii_case(url)
                        && let Some(response) = self.file_response(ctx, file).await?
                    {
                        return Ok(Some(response));
                    }
                }
            }
        }
        Ok(None)
    }
    async fn file_response(
        &self,
        ctx: &Context<'_>,
        path: &str,
    ) -> Result<Option<Response>, RequestError> {
        let Some(root) = self.root.clone() else {
            return Ok(None);
        };
        let owned = path.to_owned();
        let opened = tokio::task::spawn_blocking(move || {
            let file = root.open(&owned)?;
            let metadata = file.metadata()?;
            Ok::<_, std::io::Error>((file, metadata))
        })
        .await
        .map_err(|_| failure("resource_open_failed", StatusCode::INTERNAL_SERVER_ERROR))?;
        let (file, metadata) = match opened {
            Ok(value) => value,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(failure("resource_unavailable", StatusCode::FORBIDDEN)),
        };
        use tokio::io::AsyncReadExt;
        let reader = tokio::fs::File::from_std(file).take(metadata.len());
        let mut response = Response::new(Body::stream(
            tokio_util::io::ReaderStream::with_capacity(reader, 64 * 1024),
        ));
        response.headers_mut().insert(
            http::header::CONTENT_TYPE,
            media_type(path).parse().map_err(|_| {
                failure("invalid_resource_media", StatusCode::INTERNAL_SERVER_ERROR)
            })?,
        );
        response
            .headers_mut()
            .insert(http::header::CONTENT_LENGTH, metadata.len().into());
        response.headers_mut().insert(
            "x-content-type-options",
            http::HeaderValue::from_static("nosniff"),
        );
        let modified = metadata.modified().ok().filter(|t| *t >= UNIX_EPOCH);
        let mut policy = CachePolicy::new()
            .etag(&format!(
                "W/\"{}-{}\"",
                metadata.len(),
                modified
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ))?
            .cache_control(&self.cache_control)?;
        if let Some(modified) = modified {
            policy = policy.last_modified(modified)?;
        }
        Ok(Some(policy.apply(ctx, response)))
    }
}
impl Mapping {
    fn url(&self) -> &str {
        match self {
            Self::Directory { url, .. } | Self::File { url, .. } | Self::Embedded { url, .. } => {
                url
            }
        }
    }
}
impl Asset {
    fn response(&self, ctx: &Context<'_>, control: &str) -> Result<Response, RequestError> {
        let mut response = Response::new(Body::new(self.bytes.clone()));
        response.headers_mut().insert(
            http::header::CONTENT_TYPE,
            self.media.parse().map_err(|_| {
                failure("invalid_resource_media", StatusCode::INTERNAL_SERVER_ERROR)
            })?,
        );
        response
            .headers_mut()
            .insert(http::header::CONTENT_LENGTH, self.bytes.len().into());
        response.headers_mut().insert(
            "x-content-type-options",
            http::HeaderValue::from_static("nosniff"),
        );
        let mut hash = DefaultHasher::new();
        self.bytes.hash(&mut hash);
        Ok(CachePolicy::new()
            .etag(&format!("W/\"{:x}\"", hash.finish()))?
            .cache_control(control)?
            .apply(ctx, response))
    }
}
fn suffix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let start = path.get(..prefix.len())?;
    if !start.eq_ignore_ascii_case(prefix) {
        return None;
    }
    path.get(prefix.len()..)?
        .strip_prefix('/')
        .filter(|s| !s.is_empty())
}
fn url_path(value: &str) -> Result<String, ResourceError> {
    let value = value.trim_matches('/');
    crate::resources::validate_relative(value)?;
    Ok(format!("/{value}"))
}
fn request_path(ctx: &Context<'_>) -> Result<String, RequestError> {
    let decoded = percent_encoding::percent_decode_str(ctx.path())
        .decode_utf8()
        .map_err(|_| failure("invalid_resource_path", StatusCode::BAD_REQUEST))?;
    let path = ctx
        .environment()
        .get::<crate::RouteConfiguration>()
        .and_then(|config| config.strip_base(decoded.as_ref()))
        .unwrap_or("");
    let relative = path.trim_start_matches('/');
    Ok(format!("/{relative}"))
}
fn validate_suffix(suffix: &str) -> Result<(), RequestError> {
    crate::resources::validate_relative(suffix)
        .map_err(|_| failure("invalid_resource_path", StatusCode::BAD_REQUEST))
}
fn validate_media(value: &str) -> Result<(), ResourceError> {
    if value.parse::<http::HeaderValue>().is_err() || !value.contains('/') {
        return Err(ResourceError("invalid resource media type".into()));
    }
    Ok(())
}
fn media_type(path: &str) -> String {
    mime_guess::from_path(path)
        .first_or_octet_stream()
        .to_string()
}
fn failure(message: &str, status: StatusCode) -> RequestError {
    let mut error = RequestError::new(crate::ErrorStage::Before, message);
    error.status = status;
    error
}
fn default_icon() -> Asset {
    // An application-neutral 1x1 32-bit ICO, compiled into the library.
    let bytes: &[u8] = &[
        0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0, 32, 0, 48, 0, 0, 0, 22, 0, 0, 0, 40, 0, 0, 0, 1, 0, 0,
        0, 2, 0, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 140, 80, 40, 255, 0, 0, 0, 0,
    ];
    Asset {
        bytes: Bytes::from_static(bytes),
        media: "image/vnd.microsoft.icon".into(),
    }
}
impl Nancy {
    pub fn static_content(mut self, content: StaticContent) -> Result<Self, ResourceError> {
        let content = content.initialize()?;
        self.environment = Arc::new(self.environment.updated(content));
        crate::routing::cache_mut(&mut self.routes);
        Ok(self)
    }
}
