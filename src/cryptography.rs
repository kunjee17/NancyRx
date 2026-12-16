use crate::SecurityError;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    aead, hmac,
    rand::{SecureRandom, SystemRandom},
};
use std::{collections::BTreeMap, sync::Arc};
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectionError {
    Invalid,
    Unavailable,
    Limit,
}
impl std::fmt::Display for ProtectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invalid => "invalid protected value",
            Self::Unavailable => "protection unavailable",
            Self::Limit => "protected value limit exceeded",
        })
    }
}
impl std::error::Error for ProtectionError {}
#[derive(Clone)]
pub struct KeyBytes([u8; 64]);
impl KeyBytes {
    pub fn from_slice(bytes: &[u8]) -> Result<Self, SecurityError> {
        Ok(Self(bytes.try_into().map_err(|_| {
            SecurityError("keys require exactly 64 bytes")
        })?))
    }
    pub fn expose(&self) -> &[u8; 64] {
        &self.0
    }
}
impl Drop for KeyBytes {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
impl std::fmt::Debug for KeyBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyBytes(<redacted>)")
    }
}
pub trait KeyGenerator: Send + Sync {
    fn generate(&self) -> Result<KeyBytes, ProtectionError>;
}
pub struct SystemKeyGenerator;
impl KeyGenerator for SystemKeyGenerator {
    fn generate(&self) -> Result<KeyBytes, ProtectionError> {
        Ok(KeyBytes(random()?))
    }
}
pub trait EncryptionProvider: Send + Sync + 'static {
    fn seal(
        &self,
        nonce: [u8; 12],
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, ProtectionError>;
    fn open(
        &self,
        nonce: [u8; 12],
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, ProtectionError>;
    fn confidential_and_authenticated(&self) -> bool {
        false
    }
}
pub struct AesGcmEncryption(aead::LessSafeKey);
impl AesGcmEncryption {
    pub fn new(key: &[u8]) -> Result<Self, SecurityError> {
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, key)
            .map_err(|_| SecurityError("AES-256-GCM requires a 32-byte key"))?;
        Ok(Self(aead::LessSafeKey::new(key)))
    }
}
impl EncryptionProvider for AesGcmEncryption {
    fn seal(
        &self,
        nonce: [u8; 12],
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, ProtectionError> {
        let mut value = plaintext.to_vec();
        self.0
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad),
                &mut value,
            )
            .map_err(|_| ProtectionError::Unavailable)?;
        Ok(value)
    }
    fn open(
        &self,
        nonce: [u8; 12],
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, ProtectionError> {
        let mut value = ciphertext.to_vec();
        let plaintext = self
            .0
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad),
                &mut value,
            )
            .map_err(|_| ProtectionError::Invalid)?;
        Ok(plaintext.to_vec())
    }
    fn confidential_and_authenticated(&self) -> bool {
        true
    }
}
pub struct NoEncryption;
impl EncryptionProvider for NoEncryption {
    fn seal(&self, _: [u8; 12], _: &[u8], value: &[u8]) -> Result<Vec<u8>, ProtectionError> {
        Ok(value.to_vec())
    }
    fn open(&self, _: [u8; 12], _: &[u8], value: &[u8]) -> Result<Vec<u8>, ProtectionError> {
        Ok(value.to_vec())
    }
}
pub trait AuthenticationCodeProvider: Send + Sync + 'static {
    fn sign(&self, value: &[u8]) -> Vec<u8>;
    fn verify(&self, value: &[u8], tag: &[u8]) -> bool;
}
pub struct Sha256Hmac(hmac::Key);
impl Sha256Hmac {
    pub fn new(key: &[u8]) -> Result<Self, SecurityError> {
        if !(16..=4096).contains(&key.len()) {
            return Err(SecurityError("HMAC keys must be 16..=4096 bytes"));
        }
        Ok(Self(hmac::Key::new(hmac::HMAC_SHA256, key)))
    }
}
impl AuthenticationCodeProvider for Sha256Hmac {
    fn sign(&self, value: &[u8]) -> Vec<u8> {
        hmac::sign(&self.0, value).as_ref().to_vec()
    }
    fn verify(&self, value: &[u8], tag: &[u8]) -> bool {
        hmac::verify(&self.0, value, tag).is_ok()
    }
}
pub struct KeyMaterial {
    id: String,
    encryption: Arc<dyn EncryptionProvider>,
    authentication: Arc<dyn AuthenticationCodeProvider>,
}
impl KeyMaterial {
    pub fn new(id: &str, bytes: KeyBytes) -> Result<Self, SecurityError> {
        Self::with_providers(
            id,
            AesGcmEncryption::new(&bytes.0[..32])?,
            Sha256Hmac::new(&bytes.0[32..])?,
        )
    }
    pub fn with_providers(
        id: &str,
        encryption: impl EncryptionProvider,
        authentication: impl AuthenticationCodeProvider,
    ) -> Result<Self, SecurityError> {
        if id.is_empty()
            || id.len() > 64
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(SecurityError("invalid key identifier"));
        }
        Ok(Self {
            id: id.into(),
            encryption: Arc::new(encryption),
            authentication: Arc::new(authentication),
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn authentication(&self) -> &dyn AuthenticationCodeProvider {
        self.authentication.as_ref()
    }
}
impl std::fmt::Debug for KeyMaterial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyMaterial")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
pub trait KeyProvider: Send + Sync + 'static {
    fn active(&self) -> Result<Arc<KeyMaterial>, ProtectionError>;
    fn find(&self, id: &str) -> Result<Option<Arc<KeyMaterial>>, ProtectionError>;
}
#[derive(Clone)]
pub struct KeyRing {
    active: String,
    keys: Arc<BTreeMap<String, Arc<KeyMaterial>>>,
}
impl KeyRing {
    pub fn new(
        active: &str,
        keys: impl IntoIterator<Item = KeyMaterial>,
    ) -> Result<Self, SecurityError> {
        let mut stored = BTreeMap::new();
        for key in keys {
            if stored.len() >= 32 || stored.insert(key.id.clone(), Arc::new(key)).is_some() {
                return Err(SecurityError("duplicate or excessive protection keys"));
            }
        }
        if !stored.contains_key(active) {
            return Err(SecurityError("active protection key is missing"));
        }
        Ok(Self {
            active: active.into(),
            keys: Arc::new(stored),
        })
    }
}
impl KeyProvider for KeyRing {
    fn active(&self) -> Result<Arc<KeyMaterial>, ProtectionError> {
        self.keys
            .get(&self.active)
            .cloned()
            .ok_or(ProtectionError::Unavailable)
    }
    fn find(&self, id: &str) -> Result<Option<Arc<KeyMaterial>>, ProtectionError> {
        Ok(self.keys.get(id).cloned())
    }
}
impl std::fmt::Debug for KeyRing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyRing")
            .field("active", &self.active)
            .field("key_count", &self.keys.len())
            .finish()
    }
}
#[derive(Clone)]
pub struct Cryptography {
    keys: Arc<dyn KeyProvider>,
}
impl crate::ComponentConfiguration for Cryptography {}
impl Cryptography {
    pub fn new(keys: impl KeyProvider) -> Result<Self, SecurityError> {
        let key = keys
            .active()
            .map_err(|_| SecurityError("active key unavailable"))?;
        if !key.encryption.confidential_and_authenticated() {
            return Err(SecurityError(
                "protected values require authenticated encryption",
            ));
        }
        Ok(Self {
            keys: Arc::new(keys),
        })
    }
    pub fn protect(&self, purpose: &str, value: &[u8]) -> Result<String, ProtectionError> {
        self.seal(&format!("custom:{purpose}"), value)
    }
    pub fn unprotect(&self, purpose: &str, value: &str) -> Result<Vec<u8>, ProtectionError> {
        self.open(&format!("custom:{purpose}"), value)
    }
    pub(crate) fn seal(&self, purpose: &str, value: &[u8]) -> Result<String, ProtectionError> {
        guarded(|| {
            check_purpose(purpose)?;
            if value.len() > 16384 {
                return Err(ProtectionError::Limit);
            }
            let key = self.keys.active()?;
            if !key.encryption.confidential_and_authenticated() {
                return Err(ProtectionError::Unavailable);
            }
            let mut header = vec![1, key.id.len() as u8];
            header.extend_from_slice(key.id.as_bytes());
            let nonce = random::<12>()?;
            let aad = associated_data(purpose, &header);
            let ciphertext = key.encryption.seal(nonce, &aad, value)?;
            header.extend_from_slice(&nonce);
            header.extend(ciphertext);
            Ok(URL_SAFE_NO_PAD.encode(header))
        })
    }
    pub(crate) fn open(&self, purpose: &str, value: &str) -> Result<Vec<u8>, ProtectionError> {
        guarded(|| {
            check_purpose(purpose)?;
            if value.len() > 32768 {
                return Err(ProtectionError::Limit);
            }
            let frame = URL_SAFE_NO_PAD
                .decode(value)
                .map_err(|_| ProtectionError::Invalid)?;
            let (id, header, nonce, ciphertext) = parse_frame(&frame)?;
            let key = self.keys.find(id)?.ok_or(ProtectionError::Invalid)?;
            if !key.encryption.confidential_and_authenticated() {
                return Err(ProtectionError::Invalid);
            }
            let plaintext =
                key.encryption
                    .open(nonce, &associated_data(purpose, header), ciphertext)?;
            if plaintext.len() > 16384 {
                return Err(ProtectionError::Limit);
            }
            Ok(plaintext)
        })
    }
}
type Frame<'a> = (&'a str, &'a [u8], [u8; 12], &'a [u8]);
fn parse_frame(frame: &[u8]) -> Result<Frame<'_>, ProtectionError> {
    if frame.len() < 2 || frame[0] != 1 {
        return Err(ProtectionError::Invalid);
    }
    let length = frame[1] as usize;
    let end = 2 + length;
    if length == 0 || length > 64 || frame.len() < end + 12 + 16 {
        return Err(ProtectionError::Invalid);
    }
    let id = std::str::from_utf8(&frame[2..end]).map_err(|_| ProtectionError::Invalid)?;
    let nonce = frame[end..end + 12]
        .try_into()
        .map_err(|_| ProtectionError::Invalid)?;
    Ok((id, &frame[..end], nonce, &frame[end + 12..]))
}
fn associated_data(purpose: &str, header: &[u8]) -> Vec<u8> {
    let mut value = b"nancyrx-protection-v1\0".to_vec();
    value.extend_from_slice(purpose.as_bytes());
    value.push(0);
    value.extend_from_slice(header);
    value
}
fn check_purpose(purpose: &str) -> Result<(), ProtectionError> {
    if purpose.is_empty() || purpose.len() > 256 || purpose.bytes().any(|b| b.is_ascii_control()) {
        Err(ProtectionError::Invalid)
    } else {
        Ok(())
    }
}
fn guarded<T>(callback: impl FnOnce() -> Result<T, ProtectionError>) -> Result<T, ProtectionError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(callback))
        .unwrap_or(Err(ProtectionError::Unavailable))
}
pub(crate) fn random<const N: usize>() -> Result<[u8; N], ProtectionError> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| ProtectionError::Unavailable)?;
    Ok(bytes)
}
