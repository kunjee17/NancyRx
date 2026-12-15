use crate::{
    BindingError, ComponentConfiguration, ConfigurationError, Context, Parameters, StatusCode,
};
use hyper::body::Bytes;
use std::{
    convert::Infallible,
    io::Cursor,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::OnceCell;
#[doc = include_str!("../docs/multipart.md")]
#[derive(Clone, Debug)]
pub struct MultipartConfiguration {
    pub max_body_bytes: usize,
    pub max_parts: usize,
    pub max_file_bytes: usize,
    pub max_field_bytes: usize,
}
impl Default for MultipartConfiguration {
    fn default() -> Self {
        Self {
            max_body_bytes: 8 * 1024 * 1024,
            max_parts: 128,
            max_file_bytes: 4 * 1024 * 1024,
            max_field_bytes: 64 * 1024,
        }
    }
}
impl ComponentConfiguration for MultipartConfiguration {
    fn validate(&self) -> Result<(), ConfigurationError> {
        if self.max_body_bytes == 0
            || self.max_parts == 0
            || self.max_parts > 1024
            || self.max_file_bytes == 0
            || self.max_field_bytes == 0
        {
            Err(ConfigurationError("invalid multipart limits".into()))
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Debug)]
pub struct UploadedFile {
    pub field: String,
    filename: String,
    pub original_filename: String,
    pub content_type: Option<String>,
    body: Bytes,
}
impl UploadedFile {
    pub fn filename(&self) -> &str {
        &self.filename
    }
    pub fn bytes(&self) -> &Bytes {
        &self.body
    }
    pub fn reader(&self) -> Cursor<Bytes> {
        Cursor::new(self.body.clone())
    }
    pub fn safe_path(&self, directory: impl AsRef<Path>) -> PathBuf {
        directory.as_ref().join(&self.filename)
    }
}
#[derive(Clone, Debug, Default)]
pub struct MultipartData {
    pub fields: Parameters,
    pub files: Vec<UploadedFile>,
}
#[derive(Clone)]
struct Cache {
    body: Bytes,
    content_type: String,
    value: Arc<OnceCell<Result<Arc<MultipartData>, BindingError>>>,
}
fn content_type<'a>(ctx: &'a Context<'_>) -> &'a str {
    ctx.header("content-type").unwrap_or_default()
}
pub(crate) fn supports(ctx: &Context<'_>) -> bool {
    content_type(ctx)
        .split(';')
        .next()
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("multipart/form-data"))
}
fn invalid() -> BindingError {
    BindingError::field("$", "invalid_multipart")
}
fn limit(code: &'static str) -> BindingError {
    let mut error = BindingError::field("$", code);
    error.status = StatusCode::PAYLOAD_TOO_LARGE;
    error
}
fn parser_error(error: multer::Error) -> BindingError {
    match error {
        multer::Error::FieldSizeExceeded { .. } | multer::Error::StreamSizeExceeded { .. } => {
            limit("multipart_size_limit")
        }
        _ => invalid(),
    }
}
fn boundary(content_type: &str) -> Result<String, BindingError> {
    let boundary = multer::parse_boundary(content_type)
        .map_err(|_| BindingError::field("$", "invalid_boundary"))?;
    if boundary.is_empty()
        || boundary.len() > 70
        || boundary.ends_with(' ')
        || !boundary
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&b))
    {
        return Err(BindingError::field("$", "invalid_boundary"));
    }
    Ok(boundary)
}
fn filename(original: &str) -> String {
    let basename = original.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = basename
        .chars()
        .take(200)
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_matches('.');
    format!("upload-{}", if name.is_empty() { "file" } else { name })
}
async fn read_part(mut field: multer::Field<'_>, maximum: usize) -> Result<Bytes, BindingError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = field.chunk().await.map_err(parser_error)? {
        if chunk.len() > maximum.saturating_sub(bytes.len()) {
            return Err(limit("part_size_limit"));
        }
        bytes.extend_from_slice(&chunk);
        tokio::task::yield_now().await;
    }
    Ok(Bytes::from(bytes))
}
async fn parse(ctx: &Context<'_>) -> Result<Arc<MultipartData>, BindingError> {
    let config = ctx
        .environment()
        .get::<MultipartConfiguration>()
        .cloned()
        .unwrap_or_default();
    if ctx.body().len() > config.max_body_bytes {
        return Err(limit("multipart_body_limit"));
    }
    let boundary = boundary(content_type(ctx))?;
    let bytes = ctx.body().clone();
    let stream = futures_util::stream::once(std::future::ready(Ok::<_, Infallible>(bytes)));
    let constraints = multer::Constraints::new().size_limit(
        multer::SizeLimit::new()
            .whole_stream(config.max_body_bytes as u64)
            .per_field(config.max_file_bytes.max(config.max_field_bytes) as u64),
    );
    let mut parser = multer::Multipart::with_constraints(stream, boundary, constraints);
    let mut result = MultipartData::default();
    let mut count = 0usize;
    while let Some(field) = parser.next_field().await.map_err(parser_error)? {
        count += 1;
        if count > config.max_parts {
            return Err(limit("part_count_limit"));
        }
        let name = field
            .name()
            .filter(|name| !name.is_empty() && name.len() <= 1024)
            .ok_or_else(invalid)?
            .to_string();
        let original = field.file_name().map(str::to_string);
        let content_type = field.content_type().map(ToString::to_string);
        let maximum = if original.is_some() {
            config.max_file_bytes
        } else {
            config.max_field_bytes
        };
        let bytes = read_part(field, maximum).await?;
        if let Some(original) = original {
            result.files.push(UploadedFile {
                field: name,
                filename: filename(&original),
                original_filename: original,
                content_type,
                body: bytes,
            });
        } else {
            let value = std::str::from_utf8(&bytes)
                .map_err(|_| BindingError::field(&name, "invalid_utf8"))?;
            result.fields.append(name, value);
        }
    }
    Ok(Arc::new(result))
}
impl Context<'_> {
    pub async fn multipart(&self) -> Result<Arc<MultipartData>, BindingError> {
        if !supports(self) {
            let mut error = BindingError::field("$", "unsupported_media_type");
            error.status = StatusCode::UNSUPPORTED_MEDIA_TYPE;
            return Err(error);
        }
        let cache = self
            .extension::<Cache>()
            .filter(|cache| cache.body == *self.body() && cache.content_type == content_type(self))
            .unwrap_or_else(|| {
                let cache = Cache {
                    body: self.body().clone(),
                    content_type: content_type(self).into(),
                    value: Arc::new(OnceCell::new()),
                };
                self.insert(cache.clone());
                cache
            });
        let result = cache.value.get_or_init(|| parse(self)).await.clone();
        if let Err(error) = &result {
            self.insert(error.clone());
        }
        result
    }
}
pub(crate) fn fields(ctx: &Context<'_>) -> Result<Parameters, BindingError> {
    let cache = ctx
        .extension::<Cache>()
        .filter(|c| c.body == *ctx.body() && c.content_type == content_type(ctx))
        .ok_or_else(|| BindingError::field("$", "multipart_not_prepared"))?;
    cache
        .value
        .get()
        .ok_or_else(|| BindingError::field("$", "multipart_not_prepared"))?
        .as_ref()
        .map(|data| data.fields.clone())
        .map_err(Clone::clone)
}
