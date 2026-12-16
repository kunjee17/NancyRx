use crate::{
    ComponentConfiguration, ConfigurationError, ConnectionInfo, Context, Nancy, RequestError,
    StatusCode, TransportSecurity,
};
use ipnet::IpNet;
use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct TrustedProxies {
    networks: Vec<IpNet>,
    max_hops: usize,
}
impl ComponentConfiguration for TrustedProxies {}
impl TrustedProxies {
    pub fn new(
        networks: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, ConfigurationError> {
        let networks = networks
            .into_iter()
            .map(|value| {
                value
                    .as_ref()
                    .parse::<IpNet>()
                    .or_else(|_| value.as_ref().parse::<IpAddr>().map(IpNet::from))
                    .map_err(|_| ConfigurationError("invalid trusted proxy network".into()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if networks.is_empty() || networks.len() > 128 {
            return Err(ConfigurationError(
                "configure 1..=128 trusted proxy networks".into(),
            ));
        }
        Ok(Self {
            networks,
            max_hops: 16,
        })
    }
    pub fn max_hops(mut self, hops: usize) -> Result<Self, ConfigurationError> {
        if !(1..=64).contains(&hops) {
            return Err(ConfigurationError("invalid proxy hop limit".into()));
        }
        self.max_hops = hops;
        Ok(self)
    }
    fn trusts(&self, ip: IpAddr) -> bool {
        self.networks.iter().any(|network| network.contains(&ip))
    }
}
#[derive(Clone, Debug)]
pub struct ExternalRequest {
    pub client: IpAddr,
    pub direct_peer: SocketAddr,
    pub scheme: String,
    pub authority: Option<http::uri::Authority>,
}
#[derive(Default)]
struct Hop {
    client: Option<IpAddr>,
    scheme: Option<String>,
    authority: Option<http::uri::Authority>,
}
fn invalid() -> RequestError {
    crate::security::request_error("invalid_proxy_metadata", StatusCode::BAD_REQUEST)
}
fn address(value: &str) -> Result<IpAddr, RequestError> {
    if let Some(value) = value
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
    {
        return value
            .parse::<std::net::Ipv6Addr>()
            .map(IpAddr::V6)
            .map_err(|_| invalid());
    }
    value
        .parse()
        .or_else(|_| value.parse::<SocketAddr>().map(|value| value.ip()))
        .map_err(|_| invalid())
}
fn scheme(value: &str) -> Result<String, RequestError> {
    match value.to_ascii_lowercase().as_str() {
        "http" => Ok("http".into()),
        "https" => Ok("https".into()),
        _ => Err(invalid()),
    }
}
fn authority(value: &str) -> Result<http::uri::Authority, RequestError> {
    crate::Https::redirect(value).map_err(|_| invalid())?;
    value.parse().map_err(|_| invalid())
}
fn header(ctx: &Context<'_>, name: &str) -> Result<Option<String>, RequestError> {
    let mut total = 0;
    let mut values = Vec::new();
    for value in ctx.headers().get_all(name) {
        total += value.as_bytes().len();
        if total > 8192 {
            return Err(invalid());
        }
        values.push(value.to_str().map_err(|_| invalid())?);
    }
    Ok((!values.is_empty()).then(|| values.join(",")))
}
/// Split RFC quoted fields without treating escaped separators as delimiters.
fn split(value: &str, separator: u8) -> Result<Vec<&str>, RequestError> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (index, byte) in value.bytes().enumerate() {
        if byte.is_ascii_control() {
            return Err(invalid());
        }
        if escaped {
            escaped = false;
            continue;
        }
        if quoted && byte == b'\\' {
            escaped = true;
            continue;
        }
        if byte == b'"' {
            quoted = !quoted;
        } else if !quoted && byte == separator {
            parts.push(value[start..index].trim());
            start = index + 1;
        }
    }
    if quoted || escaped {
        return Err(invalid());
    }
    parts.push(value[start..].trim());
    if parts.iter().any(|part| part.is_empty()) {
        return Err(invalid());
    }
    Ok(parts)
}
fn unquote(value: &str) -> Result<String, RequestError> {
    if let Some(value) = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
    {
        let mut output = String::new();
        let mut escaped = false;
        for character in value.chars() {
            if escaped {
                output.push(character);
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                return Err(invalid());
            } else {
                output.push(character);
            }
        }
        if escaped {
            return Err(invalid());
        }
        Ok(output)
    } else if value.contains(['"', '\\']) || value.is_empty() {
        Err(invalid())
    } else {
        Ok(value.into())
    }
}
fn forwarded(value: &str, limit: usize) -> Result<Vec<Hop>, RequestError> {
    let entries = split(value, b',')?;
    if entries.len() > limit {
        return Err(invalid());
    }
    entries
        .into_iter()
        .map(|entry| {
            let mut hop = Hop::default();
            let mut seen = std::collections::HashSet::new();
            for field in split(entry, b';')? {
                let (key, value) = field.split_once('=').ok_or_else(invalid)?;
                let key = key.trim().to_ascii_lowercase();
                if !seen.insert(key.clone()) {
                    return Err(invalid());
                }
                let value = unquote(value.trim())?;
                match key.as_str() {
                    "for" => hop.client = Some(address(&value)?),
                    "proto" => hop.scheme = Some(scheme(&value)?),
                    "host" => hop.authority = Some(authority(&value)?),
                    "by" => {}
                    _ => {}
                }
            }
            if hop.client.is_none() {
                return Err(invalid());
            }
            Ok(hop)
        })
        .collect()
}
fn x_forwarded(ctx: &Context<'_>, limit: usize) -> Result<Vec<Hop>, RequestError> {
    let Some(value) = header(ctx, "x-forwarded-for")? else {
        return Ok(vec![]);
    };
    let clients = split(&value, b',')?;
    if clients.len() > limit {
        return Err(invalid());
    }
    let proto = header(ctx, "x-forwarded-proto")?;
    let host = header(ctx, "x-forwarded-host")?;
    let protos = proto
        .as_deref()
        .map(|value| split(value, b','))
        .transpose()?;
    let hosts = host
        .as_deref()
        .map(|value| split(value, b','))
        .transpose()?;
    for values in [&protos, &hosts].into_iter().flatten() {
        if values.len() != 1 && values.len() != clients.len() {
            return Err(invalid());
        }
    }
    clients
        .iter()
        .enumerate()
        .map(|(index, client)| {
            Ok(Hop {
                client: Some(address(client)?),
                scheme: pick(&protos, index).map(scheme).transpose()?,
                authority: pick(&hosts, index).map(authority).transpose()?,
            })
        })
        .collect()
}
pub(crate) fn prepare(ctx: &Context<'_>) -> Result<(), RequestError> {
    let Some(config) = ctx.environment().get::<TrustedProxies>() else {
        return Ok(());
    };
    let Some(connection) = ctx.extension::<ConnectionInfo>() else {
        return Ok(());
    };
    if !config.trusts(connection.peer.ip()) {
        return Ok(());
    }
    let hops = match header(ctx, "forwarded")? {
        Some(value) => forwarded(&value, config.max_hops)?,
        None => x_forwarded(ctx, config.max_hops)?,
    };
    if hops.is_empty() {
        return Ok(());
    }
    let mut client = connection.peer.ip();
    let mut selected = None;
    for hop in hops.into_iter().rev() {
        if !config.trusts(client) {
            break;
        }
        client = hop.client.ok_or_else(invalid)?;
        selected = Some(hop);
    }
    if let Some(hop) = selected {
        let scheme = hop.scheme.unwrap_or_else(|| {
            if ctx.extension::<TransportSecurity>() == Some(TransportSecurity::Tls) {
                "https"
            } else {
                "http"
            }
            .into()
        });
        ctx.insert(if scheme == "https" {
            TransportSecurity::Tls
        } else {
            TransportSecurity::Plain
        });
        ctx.insert(ExternalRequest {
            client,
            direct_peer: connection.peer,
            scheme,
            authority: hop.authority,
        });
    }
    Ok(())
}
impl Context<'_> {
    pub fn client_ip(&self) -> Option<IpAddr> {
        self.extension::<ExternalRequest>()
            .map(|request| request.client)
            .or_else(|| {
                self.extension::<ConnectionInfo>()
                    .map(|connection| connection.peer.ip())
            })
    }
    pub fn external_request(&self) -> Option<ExternalRequest> {
        self.extension::<ExternalRequest>()
    }
    pub fn external_url(&self, path: &str) -> Result<String, crate::UrlError> {
        if !path.starts_with('/') && !path.starts_with("~/") {
            return Err(crate::UrlError("external URL requires an application path"));
        }
        if path.starts_with("//") || path.contains(['\\', '\r', '\n', '#']) {
            return Err(crate::UrlError("invalid external URL path"));
        }
        let external = self
            .external_request()
            .ok_or(crate::UrlError("verified external authority unavailable"))?;
        let authority = external
            .authority
            .ok_or(crate::UrlError("verified external authority unavailable"))?;
        Ok(format!(
            "{}://{}{}",
            external.scheme,
            authority,
            self.expand_path(path)
        ))
    }
}
impl Nancy {
    pub fn trusted_proxies(mut self, config: TrustedProxies) -> Self {
        self.environment = Arc::new(self.environment.updated(config));
        crate::routing::cache_mut(&mut self.routes);
        self
    }
}

fn pick<'a>(values: &Option<Vec<&'a str>>, index: usize) -> Option<&'a str> {
    values
        .as_ref()
        .map(|values| values[if values.len() == 1 { 0 } else { index }])
}
