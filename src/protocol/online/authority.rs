//! Authlib 10.0.77 MinecraftServicesSessionService.hasJoinedServer.
//! Only the production discovery document can select the verification URL.
//! No account credentials, environment URL overrides or redirect targets.

#[cfg(test)]
mod tests;

use super::{AuthenticatedProfile, ProfileProperty, SessionVerifier, invalid, name_valid};
use base64::{Engine, engine::general_purpose::STANDARD};
use rsa::{
    PublicKey,
    pkcs1v15::{Signature, VerifyingKey},
    pkcs8::DecodePublicKey,
    signature::Verifier,
};
use serde::Deserialize;
use sha1::Sha1;
use std::io;
use std::net::IpAddr;
use std::sync::OnceLock;
use std::time::Duration;
use ureq::http::{Response, StatusCode, Uri};
use ureq::tls::RootCerts;
use ureq::{Agent, Body};

const DISCOVERY: &str = "https://discovery.minecraftservices.com/minecraft/client";
const DISCOVERY_LIMIT: u64 = 128 * 1024;
const PROFILE_LIMIT: u64 = 2 * 1024 * 1024;

/// Blocking production session verification. Share one instance between
/// authentication workers. Only discovery is cached, never a login result.
/// Construction is local. The first verification performs HTTPS discovery.
pub struct MinecraftSessionVerifier {
    client: Agent,
    endpoint: OnceLock<Uri>,
    prevent_proxy_connections: bool,
}

fn client(roots: RootCerts) -> Agent {
    Agent::config_builder()
        .tls_config(crate::crypto::http_tls(roots))
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(5)))
        .timeout_resolve(Some(Duration::from_secs(3)))
        .timeout_connect(Some(Duration::from_secs(3)))
        .max_response_header_size(16 * 1024)
        .build()
        .new_agent()
}

fn unavailable<E>(_: E) -> io::Error {
    // Avoid leaking the request URL, hash or user address into error logs.
    io::Error::other("Minecraft session service unavailable")
}

fn read_body(mut response: Response<Body>, limit: u64) -> io::Result<Vec<u8>> {
    if response.status() != StatusCode::OK {
        return Err(io::Error::other("unexpected Minecraft service response"));
    }
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(unavailable)
}

fn endpoint(body: &[u8]) -> io::Result<Uri> {
    let bad = || invalid("invalid Minecraft session discovery");
    let doc: serde_json::Value = serde_json::from_slice(body).map_err(|_| bad())?;
    let environment = doc["environment"].as_str().ok_or_else(bad)?;
    if !environment.eq_ignore_ascii_case("prod") && !environment.eq_ignore_ascii_case("production")
    {
        return Err(bad());
    }
    let raw = doc
        .pointer("/discovery/session/endpoints/verify/uri")
        .and_then(|value| value.as_str())
        .ok_or_else(bad)?;
    let uri: Uri = raw.parse().map_err(|_| bad())?;
    // Match the complete authority to exclude userinfo, ports and lookalikes.
    if uri.scheme_str() != Some("https")
        || !matches!(
            uri.authority().map(|host| host.as_str()),
            Some(
                "sessionserver.mojang.com"
                    | "session.minecraftservices.com"
                    | "sessionserver.minecraftservices.com"
                    | "api.minecraftservices.com"
            )
        )
        || uri.query().is_some()
        || raw.contains('#')
        || uri.path().len() < 2
    {
        return Err(bad());
    }
    Ok(uri)
}

impl MinecraftSessionVerifier {
    /// When enabled, include the socket peer IP in the session request
    /// (server.properties prevent-proxy-connections).
    pub fn new(prevent_proxy_connections: bool) -> Self {
        Self {
            client: client(RootCerts::WebPki),
            endpoint: OnceLock::new(),
            prevent_proxy_connections,
        }
    }

    fn discover(&self) -> io::Result<&Uri> {
        if let Some(uri) = self.endpoint.get() {
            return Ok(uri);
        }
        // Avoid holding a lock across I/O. A concurrent first login can
        // perform its own discovery. A failed request remains retryable.
        let response = self.client.get(DISCOVERY).call().map_err(unavailable)?;
        let uri = endpoint(&read_body(response, DISCOVERY_LIMIT)?)?;
        Ok(self.endpoint.get_or_init(|| uri))
    }
}

type ProfileKeys = std::sync::Arc<[VerifyingKey<Sha1>]>;

impl MinecraftSessionVerifier {
    fn profile_keys(&self) -> io::Result<ProfileKeys> {
        use std::sync::Mutex;
        use std::time::Instant;
        static CERTIFICATES: Mutex<Option<(Instant, ProfileKeys)>> = Mutex::new(None);

        let mut certificates = CERTIFICATES.lock().unwrap();
        if let Some((loaded, keys)) = certificates.as_ref() {
            let lifetime = if keys.is_empty() {
                Duration::from_secs(30)
            } else {
                Duration::from_secs(6 * 3600)
            };
            if loaded.elapsed() < lifetime {
                return Ok(keys.clone());
            }
        }
        let keys = self.fetch_profile_keys();
        let cached = keys.as_ref().cloned().unwrap_or_default();
        *certificates = Some((Instant::now(), cached));
        keys
    }

    fn fetch_profile_keys(&self) -> io::Result<ProfileKeys> {
        // Use only player-certificate keys. The profile property and
        // authentication keys in the same document serve other purposes.
        let response = self
            .client
            .get("https://api.minecraftservices.com/publickeys")
            .call()
            .map_err(unavailable)?;
        let doc: serde_json::Value =
            serde_json::from_slice(&read_body(response, DISCOVERY_LIMIT)?).map_err(unavailable)?;
        let entries = doc["playerCertificateKeys"]
            .as_array()
            .ok_or_else(|| invalid("missing player certificate keys"))?;
        let mut keys = Vec::new();
        for entry in entries {
            let encoded = entry["publicKey"]
                .as_str()
                .ok_or_else(|| invalid("invalid services public key"))?;
            let der = STANDARD.decode(encoded.trim()).map_err(unavailable)?;
            let key = PublicKey::from_public_key_der(&der).map_err(unavailable)?;
            keys.push(VerifyingKey::new(key));
        }
        Ok(keys.into())
    }
}

impl SessionVerifier for MinecraftSessionVerifier {
    fn can_validate_profile_keys(&self) -> bool {
        self.profile_keys().is_ok_and(|keys| !keys.is_empty())
    }

    fn profile_key(&self, payload: &[u8], signature: &[u8]) -> io::Result<Option<bool>> {
        let keys = self.profile_keys()?;
        if keys.is_empty() {
            return Ok(None);
        }
        let valid = Signature::try_from(signature).is_ok_and(|signature| {
            keys.iter()
                .any(|key| key.verify(payload, &signature).is_ok())
        });
        Ok(Some(valid))
    }

    fn verify(
        &self,
        name: &str,
        server_hash: &str,
        peer: IpAddr,
    ) -> io::Result<Option<AuthenticatedProfile>> {
        let digits = server_hash.strip_prefix('-').unwrap_or(server_hash);
        if !name_valid(name)
            || !(1..=40).contains(&digits.len())
            || !digits
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            || (digits.starts_with('0') && server_hash != "0")
        {
            return Err(invalid("invalid Minecraft session query"));
        }
        let mut request = self
            .client
            .get(self.discover()?.clone())
            .query("username", name)
            .query("serverId", server_hash);
        if self.prevent_proxy_connections {
            request = request.query("ip", peer.to_canonical().to_string());
        }
        let response = request.call().map_err(unavailable)?;
        if response.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        let body = read_body(response, PROFILE_LIMIT)?;
        Ok(Some(profile(&body, name)?))
    }
}

// HasJoinedMinecraftServerResponse omits the name in authlib 10.0.77.
// Preserve the requested spelling as authlib does, but reject any explicit
// conflicting identity. Canvas uses ProfileResult.profile() only, so
// profileActions and other metadata are not forwarded to the game client.
#[derive(Deserialize)]
struct Joined {
    id: String,
    name: Option<String>,
    properties: Option<serde_json::Value>,
}

fn profile(body: &[u8], requested: &str) -> io::Result<AuthenticatedProfile> {
    let bad = || invalid("invalid Minecraft session profile");
    let joined: Joined = serde_json::from_slice(body).map_err(|_| bad())?;
    if joined
        .name
        .is_some_and(|name| !name.eq_ignore_ascii_case(requested))
    {
        return Err(bad());
    }
    let id = parse_uuid(&joined.id).ok_or_else(bad)?;
    // authlib PropertyMap.Serializer accepts either signed records or an
    // object mapping each name to a sequence of unsigned values.
    let properties = match joined.properties {
        None => Vec::new(),
        Some(serde_json::Value::Array(values)) if values.len() <= 16 => values
            .into_iter()
            .map(|value| serde_json::from_value(value).map_err(|_| bad()))
            .collect::<io::Result<Vec<ProfileProperty>>>()?,
        Some(serde_json::Value::Object(map)) if map.len() <= 16 => {
            let mut result = Vec::new();
            for (name, values) in map {
                let values = values.as_array().ok_or_else(bad)?;
                if result.len() + values.len() > 16 || name.encode_utf16().count() > 64 {
                    return Err(bad());
                }
                for value in values {
                    result.push(ProfileProperty {
                        name: name.clone(),
                        value: value.as_str().ok_or_else(bad)?.to_owned(),
                        signature: None,
                    });
                }
            }
            result
        }
        _ => return Err(bad()),
    };
    let user = AuthenticatedProfile {
        id,
        name: requested.to_owned(),
        properties,
    };
    if !user.valid_for(requested) {
        return Err(bad());
    }
    Ok(user)
}

fn parse_uuid(id: &str) -> Option<[u8; 16]> {
    let mut value = 0u128;
    if !matches!(id.len(), 32 | 36) {
        return None;
    }
    for (index, byte) in id.bytes().enumerate() {
        if id.len() == 36 && matches!(index, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return None;
            }
        } else {
            value = (value << 4) | u128::from(char::from(byte).to_digit(16)?);
        }
    }
    (value != 0).then_some(value.to_be_bytes())
}
