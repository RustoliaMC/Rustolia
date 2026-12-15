//! JSON configuration and HTTP transport for the moderation services.

use super::*;
use serde_json::{Map, Value};
use std::{io::Read, path::PathBuf, time::Duration};
use ureq::{
    http::Uri,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

#[derive(Clone)]
pub struct PlayerSafetyCredentials {
    pub tenant_id: String,
    pub application_id: String,
    pub scope: String,
    pub certificate_path: PathBuf,
    pub certificate_password: String,
}

impl PlayerSafetyCredentials {
    pub fn authority(&self) -> String {
        format!("https://login.microsoftonline.com/{}/", self.tenant_id)
    }
}

/// Acquires a certificate-based OAuth token. Implementations may cache and refresh it.
pub trait PlayerSafetyTokenSource: Sync {
    fn token(&self, credentials: &PlayerSafetyCredentials) -> Result<String, RequestFailed>;
}

impl<F> PlayerSafetyTokenSource for F
where
    F: Fn(&PlayerSafetyCredentials) -> Result<String, RequestFailed> + Sync,
{
    fn token(&self, credentials: &PlayerSafetyCredentials) -> Result<String, RequestFailed> {
        self(credentials)
    }
}

pub struct FilterConfig {
    pub backend: Backend,
    pub strategy: IgnoreStrategy,
    pub max_concurrent_requests: usize,
    pub credentials: Option<PlayerSafetyCredentials>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ConfigError {
    UnsupportedVersion(i32),
    InvalidJson,
    InvalidField(&'static str),
}

fn object(value: &Value) -> Result<&Map<String, Value>, ConfigError> {
    value.as_object().ok_or(ConfigError::InvalidJson)
}

fn text<'a>(
    map: &'a Map<String, Value>,
    key: &'static str,
    default: Option<&'a str>,
) -> Result<&'a str, ConfigError> {
    match map.get(key) {
        Some(Value::String(value)) => Ok(value),
        None if default.is_some() => Ok(default.unwrap_or_default()),
        _ => Err(ConfigError::InvalidField(key)),
    }
}

fn int(map: &Map<String, Value>, key: &'static str, default: i32) -> Result<i32, ConfigError> {
    match map.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or(ConfigError::InvalidField(key)),
    }
}

fn endpoint(base: &Uri, path: &str) -> Option<String> {
    let resolved = if path.contains("://") {
        path.to_owned()
    } else if path.starts_with("//") {
        format!("{}:{path}", base.scheme_str()?)
    } else {
        let suffix = if path.starts_with('/') {
            path.to_owned()
        } else {
            let parent = base
                .path()
                .rsplit_once('/')
                .map_or("", |(parent, _)| parent);
            format!("{parent}/{path}")
        };
        let (path, query) = suffix
            .split_once('?')
            .map_or((suffix.as_str(), ""), |(a, b)| (a, b));
        let mut parts = Vec::new();
        for part in path.split('/').skip(1) {
            match part {
                "." => {}
                ".." => {
                    parts.pop();
                }
                other => parts.push(other),
            }
        }
        let query = if suffix.contains('?') {
            format!("?{query}")
        } else {
            String::new()
        };
        format!(
            "{}://{}/{}{query}",
            base.scheme_str()?,
            base.authority()?,
            parts.join("/")
        )
    };
    let uri: Uri = resolved.parse().ok()?;
    if !matches!(uri.scheme_str()?, "http" | "https") || uri.authority().is_none() {
        return None;
    }
    Some(resolved)
}

impl FilterConfig {
    pub fn parse(version: i32, config: &str) -> Result<Option<Self>, ConfigError> {
        if config.trim().is_empty() {
            return Ok(None);
        }
        if !matches!(version, 0 | 1) {
            return Err(ConfigError::UnsupportedVersion(version));
        }
        let json: Value = serde_json::from_str(config).map_err(|_| ConfigError::InvalidJson)?;
        let map = object(&json)?;
        let host: Uri = text(map, "apiServer", None)?
            .parse()
            .map_err(|_| ConfigError::InvalidField("apiServer"))?;
        if !matches!(host.scheme_str(), Some("http" | "https")) || host.authority().is_none() {
            return Err(ConfigError::InvalidField("apiServer"));
        }
        let server_id = text(map, "serverId", Some(""))?.to_owned();
        let room_id = text(map, "roomId", Some("Java:Chat"))?.to_owned();
        let strategy = IgnoreStrategy::select(int(map, "hashesToDrop", -1)?);
        let max = int(map, "maxConcurrentRequests", 7)?;
        if max <= 0 {
            return Err(ConfigError::InvalidField("maxConcurrentRequests"));
        }
        let (backend, credentials) = if version == 0 {
            let api_key = text(map, "apiKey", None)?.to_owned();
            if api_key.is_empty() {
                return Err(ConfigError::InvalidField("apiKey"));
            }
            let endpoints = match map.get("endpoints") {
                Some(value) => object(value)?,
                None => &Map::new(),
            };
            let path = text(endpoints, "chat", Some("v1/chat"))?;
            let chat_endpoint =
                endpoint(&host, &format!("/{path}")).ok_or(ConfigError::InvalidField("chat"))?;
            let join_endpoint = endpoint(
                &host,
                &format!("/{}", text(endpoints, "join", Some("v1/join"))?),
            )
            .ok_or(ConfigError::InvalidField("join"))?;
            let leave_endpoint = endpoint(
                &host,
                &format!("/{}", text(endpoints, "leave", Some("v1/leave"))?),
            )
            .ok_or(ConfigError::InvalidField("leave"))?;
            (
                Backend::Legacy(LegacyTextFilter {
                    api_key,
                    server_id,
                    room_id,
                    rule_id: int(map, "ruleId", 1)?,
                    chat_endpoint,
                    join_endpoint,
                    leave_endpoint,
                    legacy_chat_schema: path == "v1/chat",
                }),
                None,
            )
        } else {
            let path = text(map, "apiPath", None)?;
            let endpoint = endpoint(&host, path).ok_or(ConfigError::InvalidField("apiPath"))?;
            let fully_filtered_events = map
                .get("fullyFilteredEvents")
                .and_then(Value::as_array)
                .ok_or(ConfigError::InvalidField("fullyFilteredEvents"))?
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .ok_or(ConfigError::InvalidField("fullyFilteredEvents"))
                })
                .collect::<Result<_, _>>()?;
            let timeout = int(map, "connectionReadTimeoutMs", 2000)?;
            let read_timeout_ms = u32::try_from(timeout)
                .map_err(|_| ConfigError::InvalidField("connectionReadTimeoutMs"))?;
            let credentials = PlayerSafetyCredentials {
                tenant_id: text(map, "tenantId", None)?.into(),
                application_id: text(map, "applicationId", None)?.into(),
                scope: text(map, "scope", None)?.into(),
                certificate_path: text(map, "certificatePath", None)?.into(),
                certificate_password: text(map, "certificatePassword", Some(""))?.into(),
            };
            (
                Backend::PlayerSafety(PlayerSafetyServiceTextFilter {
                    endpoint,
                    room_id,
                    server_id,
                    fully_filtered_events,
                    read_timeout_ms,
                }),
                Some(credentials),
            )
        };
        Ok(Some(Self {
            backend,
            credentials,
            strategy,
            max_concurrent_requests: max as usize,
        }))
    }

    pub fn into_http_filter<T: PlayerSafetyTokenSource>(
        self,
        tokens: T,
    ) -> Option<ServerTextFilter<HttpFilterTransport<T>>> {
        let transport = HttpFilterTransport {
            tokens,
            credentials: self.credentials,
        };
        ServerTextFilter::new(
            self.backend,
            self.strategy,
            transport,
            self.max_concurrent_requests,
        )
    }
}

pub struct HttpFilterTransport<T> {
    pub tokens: T,
    pub credentials: Option<PlayerSafetyCredentials>,
}

fn basic_header(key: &str) -> String {
    let bytes: Vec<_> = key
        .chars()
        .map(|ch| if ch.is_ascii() { ch as u8 } else { b'?' })
        .collect();
    format!("Basic {}", openssl::base64::encode_block(&bytes))
}

fn mask_indices(value: &Value) -> Result<Vec<i32>, RequestFailed> {
    value
        .as_array()
        .ok_or(RequestFailed)?
        .iter()
        .map(|item| {
            match item {
                Value::Number(n) => n
                    .as_i64()
                    .map(|value| value as i32)
                    .or_else(|| n.as_f64().map(|value| value as i32)),
                Value::String(text) => text.parse().ok(),
                _ => None,
            }
            .ok_or(RequestFailed)
        })
        .collect()
}

fn boolean(map: &Map<String, Value>, key: &str, default: bool) -> Result<bool, RequestFailed> {
    match map.get(key) {
        None => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(RequestFailed),
    }
}

fn decode_response(value: Value, safety: bool) -> Result<Response, RequestFailed> {
    let response = value.as_object().ok_or(RequestFailed)?;
    if safety {
        let Some(result) = response.get("result") else {
            return Ok(Response::PlayerSafety(None));
        };
        let result = result.as_object().ok_or(RequestFailed)?;
        let filtered = boolean(result, "filtered", true)?;
        if !filtered {
            return Ok(Response::PlayerSafety(Some(SafetyResult {
                filtered: Some(false),
                events: vec![],
                redacted_text_indices: vec![],
            })));
        }
        let events = match result.get("events") {
            None => vec![],
            Some(events) => events
                .as_array()
                .ok_or(RequestFailed)?
                .iter()
                .map(|event| {
                    let event = event.as_object().ok_or(RequestFailed)?;
                    match event.get("id") {
                        None => Ok(String::new()),
                        Some(id) => id.as_str().map(str::to_owned).ok_or(RequestFailed),
                    }
                })
                .collect::<Result<_, _>>()?,
        };
        let redacted_text_indices = result
            .get("redactedTextIndex")
            .map(mask_indices)
            .transpose()?
            .unwrap_or_default();
        Ok(Response::PlayerSafety(Some(SafetyResult {
            filtered: Some(true),
            events,
            redacted_text_indices,
        })))
    } else {
        let accepted = boolean(response, "response", false)?;
        if accepted {
            return Ok(Response::Legacy(LegacyResponse {
                response: true,
                ..LegacyResponse::default()
            }));
        }
        let hashed = response
            .get("hashed")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let hashes = if hashed.is_some() {
            response.get("hashes").map(mask_indices).transpose()?
        } else {
            None
        };
        Ok(Response::Legacy(LegacyResponse {
            response: false,
            hashed,
            hashes,
        }))
    }
}

impl<T: PlayerSafetyTokenSource> FilterTransport for HttpFilterTransport<T> {
    fn post(&self, request: Request<'_>) -> Result<Response, RequestFailed> {
        let (authorization, safety) = match request.authorization {
            Authorization::BasicKey(key) => (basic_header(key), false),
            Authorization::PlayerSafety => {
                let token = self
                    .tokens
                    .token(self.credentials.as_ref().ok_or(RequestFailed)?)?;
                (format!("Bearer {token}"), true)
            }
        };
        let presence = request
            .fields
            .iter()
            .all(|(key, _)| !matches!(*key, "text" | "data"));
        let payload = Value::Object(
            request
                .fields
                .into_iter()
                .map(|(key, value)| {
                    let value = match value {
                        Field::Text(text) => Value::String(text.to_owned()),
                        Field::Owned(text) => Value::String(text),
                        Field::Integer(number) => Value::from(number),
                    };
                    (key.into(), value)
                })
                .collect(),
        );
        let agent = ureq::Agent::config_builder()
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .timeout_connect(Some(Duration::from_millis(
                request.connect_timeout_ms.into(),
            )))
            .timeout_recv_response(
                (request.read_timeout_ms != 0)
                    .then(|| Duration::from_millis(request.read_timeout_ms.into())),
            )
            .timeout_recv_body(
                (request.read_timeout_ms != 0)
                    .then(|| Duration::from_millis(request.read_timeout_ms.into())),
            )
            .build()
            .new_agent();
        let mut response = agent
            .post(request.endpoint)
            .header("Authorization", authorization.as_str())
            .header("Content-Type", request.content_type)
            .header("Accept", request.accept)
            .header("User-Agent", request.user_agent)
            .send(payload.to_string().as_bytes())
            .map_err(|_| RequestFailed)?;
        if !response.status().is_success() {
            return Err(RequestFailed);
        }
        if response.status().as_u16() == 204 || presence {
            return Ok(Response::NoContent);
        }
        const MAX_RESPONSE: u64 = 1_048_576;
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(MAX_RESPONSE + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| RequestFailed)?;
        if bytes.len() as u64 > MAX_RESPONSE {
            return Err(RequestFailed);
        }
        let value = serde_json::from_slice(&bytes).map_err(|_| RequestFailed)?;
        decode_response(value, safety)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_http_json_distinguishes_accept_reject_and_partial() {
        let Response::Legacy(accepted) =
            decode_response(json!({"response": true, "hashes": false}), false).unwrap()
        else {
            panic!("legacy response");
        };
        assert!(accepted.response);
        let Response::Legacy(partial) = decode_response(
            json!({"response": false, "hashed": "a#", "hashes": [1]}),
            false,
        )
        .unwrap() else {
            panic!("legacy response");
        };
        assert_eq!(partial.hashes, Some(vec![1]));
        assert!(decode_response(json!({"hashed": "a#", "hashes": false}), false).is_err());
        assert_eq!(basic_header("text:api"), "Basic dGV4dDphcGk=");
    }

    #[test]
    fn player_safety_config_resolves_relative_endpoint_and_timeout() {
        let input = json!({
            "apiServer": "https://example.test/root/other",
            "apiPath": "../api/chat?format=json",
            "scope": "scope", "tenantId": "tenant", "applicationId": "app",
            "certificatePath": "certificate.pfx",
            "fullyFilteredEvents": ["drop"], "connectionReadTimeoutMs": 3000
        });
        let config = FilterConfig::parse(1, &input.to_string()).unwrap().unwrap();
        assert_eq!(
            config.credentials.unwrap().authority(),
            "https://login.microsoftonline.com/tenant/"
        );
        let Backend::PlayerSafety(filter) = config.backend else {
            panic!("player safety config");
        };
        assert_eq!(filter.endpoint, "https://example.test/api/chat?format=json");
        assert_eq!(filter.read_timeout_ms, 3000);
        assert!(filter.fully_filtered_events.contains("drop"));
        let response = json!({"result": {"events": [{"id": "drop"}], "redactedTextIndex": [0]}});
        let Response::PlayerSafety(result) = decode_response(response, true).unwrap() else {
            panic!("player safety response");
        };
        assert_eq!(
            filter.filter(IgnoreStrategy::Never, "a", result),
            FilterMask::FullyFiltered
        );
    }
}
