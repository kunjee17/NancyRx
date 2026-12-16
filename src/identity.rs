use crate::{Context, StatusCode};
use std::{
    any::{Any, TypeId},
    collections::HashMap,
    sync::Arc,
};

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Claim {
    pub kind: String,
    pub value: String,
    pub issuer: Option<String>,
}
impl Claim {
    pub fn new(kind: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            value: value.into(),
            issuer: None,
        }
    }
    pub fn issuer(mut self, issuer: impl Into<String>) -> Self {
        self.issuer = Some(issuer.into());
        self
    }
}
impl std::fmt::Debug for Claim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Claim")
            .field("kind", &self.kind)
            .field("value", &"<redacted>")
            .finish()
    }
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    scheme: Option<String>,
    subject: String,
    claims: Vec<Claim>,
}
impl Identity {
    pub fn anonymous() -> Self {
        Self::default()
    }
    pub fn authenticated(scheme: impl Into<String>, subject: impl Into<String>) -> Self {
        Self {
            scheme: Some(scheme.into()),
            subject: subject.into(),
            claims: vec![],
        }
    }
    pub fn claim(mut self, kind: impl Into<String>, value: impl Into<String>) -> Self {
        self.claims.push(Claim::new(kind, value));
        self
    }
    pub fn with_claim(mut self, claim: Claim) -> Self {
        self.claims.push(claim);
        self
    }
    pub fn is_authenticated(&self) -> bool {
        self.scheme
            .as_ref()
            .is_some_and(|scheme| !scheme.is_empty())
    }
    pub fn scheme(&self) -> Option<&str> {
        self.scheme.as_deref()
    }
    pub fn subject(&self) -> &str {
        &self.subject
    }
    pub fn claims(&self) -> impl Iterator<Item = &Claim> {
        self.claims.iter()
    }
}
type Domains = Arc<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>;
#[doc = include_str!("../docs/security.md")]
#[derive(Clone, Default)]
pub struct Principal {
    identities: Arc<Vec<Identity>>,
    domains: Domains,
}
impl Principal {
    pub fn new(identities: impl IntoIterator<Item = Identity>) -> Self {
        Self {
            identities: Arc::new(identities.into_iter().collect()),
            ..Default::default()
        }
    }
    pub fn anonymous() -> Self {
        Self::default()
    }
    pub fn authenticated(subject: impl Into<String>) -> Self {
        Self::new([Identity::authenticated("application", subject)])
    }
    pub fn identity(&self) -> Option<&Identity> {
        self.identities.first()
    }
    pub fn identities(&self) -> impl Iterator<Item = &Identity> {
        self.identities.iter()
    }
    pub fn is_authenticated(&self) -> bool {
        self.identity().is_some_and(Identity::is_authenticated)
    }
    pub fn subject(&self) -> Option<&str> {
        self.identity().map(Identity::subject)
    }
    pub fn claims(&self) -> impl Iterator<Item = &Claim> {
        self.identities.iter().flat_map(Identity::claims)
    }
    pub fn has_claim(&self, check: impl Fn(&Claim) -> bool) -> bool {
        self.claims().any(check)
    }
    pub fn claim(mut self, kind: impl Into<String>, value: impl Into<String>) -> Self {
        if Arc::make_mut(&mut self.identities).is_empty() {
            Arc::make_mut(&mut self.identities).push(Identity::anonymous());
        }
        Arc::make_mut(&mut self.identities)[0]
            .claims
            .push(Claim::new(kind, value));
        self
    }
    pub fn with_domain<T: Send + Sync + 'static>(mut self, value: T) -> Self {
        Arc::make_mut(&mut self.domains).insert(TypeId::of::<T>(), Arc::new(value));
        self
    }
    pub fn domain<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.domains
            .get(&TypeId::of::<T>())?
            .clone()
            .downcast()
            .ok()
    }
    pub(crate) fn with_scheme(mut self, scheme: &str) -> Self {
        if let Some(identity) = Arc::make_mut(&mut self.identities).first_mut()
            && identity.is_authenticated()
        {
            identity.scheme = Some(scheme.into());
        }
        self
    }
}
impl std::fmt::Debug for Principal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Principal")
            .field("authenticated", &self.is_authenticated())
            .field("identities", &self.identities.len())
            .finish_non_exhaustive()
    }
}
#[derive(Clone)]
pub struct ClaimRequirement(Arc<dyn Fn(&Claim) -> bool + Send + Sync>);
impl ClaimRequirement {
    pub fn new(check: impl Fn(&Claim) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(check))
    }
    pub fn is(kind: impl Into<String>, value: impl Into<String>) -> Self {
        let kind = kind.into();
        let value = value.into();
        Self::new(move |claim| claim.kind == kind && claim.value == value)
    }
}
type Predicate = Arc<dyn Fn(&Principal) -> bool + Send + Sync>;
#[derive(Clone)]
pub struct Authorization {
    authenticated: bool,
    all: Vec<ClaimRequirement>,
    any: Option<Vec<ClaimRequirement>>,
    predicate: Option<Predicate>,
}
impl Authorization {
    pub fn authenticated() -> Self {
        Self {
            authenticated: true,
            all: vec![],
            any: None,
            predicate: None,
        }
    }
    pub fn anonymous() -> Self {
        Self {
            authenticated: false,
            ..Self::authenticated()
        }
    }
    pub fn all_claims(requirements: impl IntoIterator<Item = ClaimRequirement>) -> Self {
        Self {
            all: requirements.into_iter().collect(),
            ..Self::authenticated()
        }
    }
    pub fn any_claim(requirements: impl IntoIterator<Item = ClaimRequirement>) -> Self {
        Self {
            any: Some(requirements.into_iter().collect()),
            ..Self::authenticated()
        }
    }
    pub fn predicate(check: impl Fn(&Principal) -> bool + Send + Sync + 'static) -> Self {
        Self {
            predicate: Some(Arc::new(check)),
            ..Self::authenticated()
        }
    }
    pub fn allows(&self, principal: &Principal) -> bool {
        (!self.authenticated || principal.is_authenticated())
            && self
                .all
                .iter()
                .all(|check| principal.has_claim(|claim| (check.0)(claim)))
            && self.any.as_ref().is_none_or(|checks| {
                checks
                    .iter()
                    .any(|check| principal.has_claim(|claim| (check.0)(claim)))
            })
            && self.predicate.as_ref().is_none_or(|check| check(principal))
    }
    pub fn and(self, other: Self) -> Self {
        Self {
            authenticated: self.authenticated || other.authenticated,
            predicate: Some(Arc::new(move |principal| {
                self.allows(principal) && other.allows(principal)
            })),
            ..Self::anonymous()
        }
    }
    pub(crate) fn denial(&self, principal: &Principal) -> Option<StatusCode> {
        if self.authenticated && !principal.is_authenticated() {
            Some(StatusCode::UNAUTHORIZED)
        } else if !self.allows(principal) {
            Some(StatusCode::FORBIDDEN)
        } else {
            None
        }
    }
}
impl Context<'_> {
    pub fn user(&self) -> Principal {
        self.extension::<Principal>().unwrap_or_default()
    }
    pub fn set_user(&self, user: Principal) {
        if user.is_authenticated() {
            crate::security::mark_private(self);
        }
        self.insert(user);
    }
}
