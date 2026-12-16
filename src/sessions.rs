use crate::{ComponentConfiguration, Context, CookieSettings, Cryptography, Nancy, SecurityError};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::sync::{Arc, Mutex};

pub trait SessionSerializer: Send + Sync + 'static {
    fn serialize(&self, values: &Map<String, Value>) -> Result<Vec<u8>, SecurityError>;
    fn deserialize(&self, bytes: &[u8]) -> Result<Map<String, Value>, SecurityError>;
}
pub struct JsonSessionSerializer;
impl SessionSerializer for JsonSessionSerializer {
    fn serialize(&self, values: &Map<String, Value>) -> Result<Vec<u8>, SecurityError> {
        serde_json::to_vec(values).map_err(|_| SecurityError("session serialization failed"))
    }
    fn deserialize(&self, bytes: &[u8]) -> Result<Map<String, Value>, SecurityError> {
        serde_json::from_slice(bytes).map_err(|_| SecurityError("session deserialization failed"))
    }
}
#[derive(Clone)]
pub struct Sessions {
    pub cookie: CookieSettings,
    pub lifetime: u64,
    crypto: Cryptography,
    serializer: Arc<dyn SessionSerializer>,
}
impl ComponentConfiguration for Sessions {}
impl Sessions {
    fn purpose(&self) -> String {
        format!(
            "session-v1:{}:{}:{}",
            self.cookie.name,
            self.cookie.path,
            self.cookie.domain.as_deref().unwrap_or("")
        )
    }
    pub fn cookie(crypto: Cryptography) -> Self {
        Self {
            cookie: CookieSettings::new("_nrx_session"),
            lifetime: 3600,
            crypto,
            serializer: Arc::new(JsonSessionSerializer),
        }
    }
    pub fn serializer(mut self, serializer: impl SessionSerializer) -> Self {
        self.serializer = Arc::new(serializer);
        self
    }
    fn validate(&self) -> Result<(), SecurityError> {
        self.cookie.validate()?;
        if self.lifetime == 0 || self.lifetime > 31536000 {
            return Err(SecurityError("invalid session lifetime"));
        }
        Ok(())
    }
}
#[derive(Default)]
struct Data {
    values: Map<String, Value>,
    dirty: bool,
}
#[derive(Clone)]
pub struct Session {
    data: Arc<Mutex<Data>>,
    serializer: Arc<dyn SessionSerializer>,
    enabled: bool,
}
impl Session {
    fn disabled() -> Self {
        Self {
            data: Arc::new(Mutex::new(Data::default())),
            serializer: Arc::new(JsonSessionSerializer),
            enabled: false,
        }
    }
    fn enabled(&self) -> Result<(), SecurityError> {
        if self.enabled {
            Ok(())
        } else {
            Err(SecurityError("sessions are disabled"))
        }
    }
    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, SecurityError> {
        self.enabled()?;
        let data = self.data.lock().unwrap_or_else(|e| e.into_inner());
        data.values
            .get(name)
            .map(|value| {
                serde_json::from_value(value.clone())
                    .map_err(|_| SecurityError("session value type mismatch"))
            })
            .transpose()
    }
    pub fn insert<T: Serialize>(&self, name: &str, value: T) -> Result<(), SecurityError> {
        self.enabled()?;
        if name.is_empty() || name.len() > 128 {
            return Err(SecurityError("invalid session key"));
        }
        let value = serde_json::to_value(value)
            .map_err(|_| SecurityError("session serialization failed"))?;
        self.change(|values| {
            values.insert(name.into(), value);
        })
    }
    pub fn remove(&self, name: &str) -> Result<(), SecurityError> {
        self.enabled()?;
        self.change(|values| {
            values.remove(name);
        })
    }
    pub fn clear(&self) -> Result<(), SecurityError> {
        self.enabled()?;
        self.change(Map::clear)
    }
    pub fn len(&self) -> Result<usize, SecurityError> {
        self.enabled()?;
        Ok(self
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values
            .len())
    }
    pub fn is_empty(&self) -> Result<bool, SecurityError> {
        Ok(self.len()? == 0)
    }
    pub fn has_changed(&self) -> bool {
        self.data.lock().unwrap_or_else(|e| e.into_inner()).dirty
    }
    fn change(&self, change: impl FnOnce(&mut Map<String, Value>)) -> Result<(), SecurityError> {
        let mut data = self.data.lock().unwrap_or_else(|e| e.into_inner());
        let mut values = data.values.clone();
        change(&mut values);
        let bytes = self
            .serializer
            .serialize(&values)
            .map_err(|_| SecurityError("session serialization failed"))?;
        if bytes.len() > 1800 || values.len() > 64 {
            return Err(SecurityError("session size limit exceeded"));
        }
        data.values = values;
        data.dirty = true;
        Ok(())
    }
}
impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}
#[derive(Serialize, serde::Deserialize)]
struct Envelope {
    issued: u64,
    expires: u64,
    data: String,
}
pub(crate) fn prepare(ctx: &Context<'_>) -> Result<(), SecurityError> {
    let Some(config) = ctx.environment().get::<Sessions>() else {
        return Ok(());
    };
    let mut values = Map::new();
    if let Some(cookie) = ctx.cookie(&config.cookie.name)? {
        let restored = config
            .crypto
            .open(&config.purpose(), &cookie)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Envelope>(&bytes).ok())
            .filter(|env| {
                crate::security::valid_time(env.issued, env.expires, crate::security::now(ctx))
            })
            .and_then(|env| URL_SAFE_NO_PAD.decode(env.data).ok())
            .filter(|bytes| bytes.len() <= 1800)
            .and_then(|bytes| config.serializer.deserialize(&bytes).ok())
            .filter(|values| values.len() <= 64);
        match restored {
            Some(restored) => values = restored,
            None => ctx.delete_cookie(&config.cookie)?,
        }
    }
    if let Some(culture) = values.get("CurrentCulture").and_then(Value::as_str) {
        crate::security::mark_private(ctx);
        ctx.insert(crate::SessionCulture(culture.into()));
    }
    ctx.insert(Session {
        data: Arc::new(Mutex::new(Data {
            values,
            dirty: false,
        })),
        serializer: config.serializer.clone(),
        enabled: true,
    });
    Ok(())
}
pub(crate) fn persist(ctx: &Context<'_>) -> Result<(), SecurityError> {
    let Some(config) = ctx.environment().get::<Sessions>() else {
        return Ok(());
    };
    let Some(session) = ctx.extension::<Session>() else {
        return Ok(());
    };
    let data = session.data.lock().unwrap_or_else(|e| e.into_inner());
    if !data.dirty {
        return Ok(());
    }
    if data.values.is_empty() {
        return ctx.delete_cookie(&config.cookie);
    }
    let expires = crate::security::expiry(ctx, config.lifetime)
        .map_err(|_| SecurityError("session expiry unavailable"))?;
    let envelope = Envelope {
        issued: crate::security::now(ctx),
        expires,
        data: URL_SAFE_NO_PAD.encode(config.serializer.serialize(&data.values)?),
    };
    let bytes =
        serde_json::to_vec(&envelope).map_err(|_| SecurityError("session serialization failed"))?;
    let token = config
        .crypto
        .seal(&config.purpose(), &bytes)
        .map_err(|_| SecurityError("session protection failed"))?;
    ctx.set_cookie(&config.cookie, &token, None)
}
impl Context<'_> {
    pub fn session(&self) -> Session {
        crate::security::mark_private(self);
        self.extension::<Session>()
            .unwrap_or_else(Session::disabled)
    }
}
impl Nancy {
    pub fn sessions(mut self, config: Sessions) -> Result<Self, SecurityError> {
        config.validate()?;
        self.environment = Arc::new(self.environment.updated(config));
        crate::routing::cache_mut(&mut self.routes);
        Ok(self)
    }
}
