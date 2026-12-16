//! Minecraft services discovery and profile lookup with injectable transport.
use crate::util_core::text::string_util::is_reasonable_player_name;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};
use std::{fmt, io, thread};

pub const DISCOVERY_REFRESH: Duration = Duration::from_secs(24 * 60 * 60);
pub const DISCOVERY_RETRY: Duration = Duration::from_secs(60);
pub const PRODUCTION_DISCOVERY_URL: &str =
    "https://discovery.minecraftservices.com/minecraft/client";
pub const STAGING_DISCOVERY_URL: &str =
    "https://discovery-staging.minecraftservices.com/minecraft/client";

pub fn discovery_url<'a>(environment: Option<&str>, configured_host: Option<&'a str>) -> &'a str {
    match environment {
        Some(name) if name.eq_ignore_ascii_case("prod") => PRODUCTION_DISCOVERY_URL,
        Some(name) if name.eq_ignore_ascii_case("staging") => STAGING_DISCOVERY_URL,
        _ => configured_host.unwrap_or(PRODUCTION_DISCOVERY_URL),
    }
}

pub const PROFILE_PAGE_SIZE: usize = 10;
pub const MAX_PROFILE_ATTEMPTS: usize = 3;
pub const PAGE_DELAY: Duration = Duration::from_millis(100);
pub const FAILURE_DELAY: Duration = Duration::from_millis(750);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Service {
    Authentication,
    Profiles,
    Session,
    Player,
    Telemetry,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Endpoint {
    pub uri: String,
    pub valid_uris: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum DiscoveryResponse {
    #[default]
    Offline,
    Online(BTreeMap<Service, BTreeMap<String, Endpoint>>),
}

impl DiscoveryResponse {
    /// Parses Authlib's discovery envelope. An empty or JSON null body is an
    /// absent response, while an explicit offline response is a cached value.
    pub fn from_json(body: &str) -> Result<Option<Self>, serde_json::Error> {
        if body.trim().is_empty() {
            return Ok(None);
        }
        let response: Option<DiscoveryEnvelope> = serde_json::from_str(body)?;
        Ok(response.map(|response| {
            if response.environment.as_deref() == Some("offline") {
                return Self::Offline;
            }
            let discovery = response.discovery.unwrap_or_default();
            let services = [
                (Service::Authentication, discovery.authentication),
                (Service::Profiles, discovery.profiles),
                (Service::Session, discovery.session),
                (Service::Player, discovery.player),
                (Service::Telemetry, discovery.telemetry),
            ];
            Self::Online(
                services
                    .into_iter()
                    .filter_map(|(service, endpoints)| {
                        let endpoints = endpoints?.endpoints?;
                        Some((
                            service,
                            endpoints
                                .into_iter()
                                .filter_map(|(key, endpoint)| {
                                    let endpoint = endpoint?;
                                    Some((
                                        key,
                                        Endpoint {
                                            uri: endpoint.uri?,
                                            valid_uris: endpoint.valid_uris.unwrap_or_default(),
                                        },
                                    ))
                                })
                                .collect(),
                        ))
                    })
                    .collect(),
            )
        }))
    }
}

#[derive(Deserialize)]
struct DiscoveryEnvelope {
    environment: Option<String>,
    discovery: Option<DiscoveredServices>,
}

#[derive(Default, Deserialize)]
struct DiscoveredServices {
    authentication: Option<DiscoveredEndpoints>,
    profiles: Option<DiscoveredEndpoints>,
    session: Option<DiscoveredEndpoints>,
    player: Option<DiscoveredEndpoints>,
    telemetry: Option<DiscoveredEndpoints>,
}

#[derive(Deserialize)]
struct DiscoveredEndpoints {
    endpoints: Option<BTreeMap<String, Option<DiscoveredEndpoint>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiscoveredEndpoint {
    uri: Option<String>,
    valid_uris: Option<Vec<String>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProfileError {
    ServiceUnavailable,
    NotFound,
    Client {
        status: Option<u16>,
        message: String,
    },
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ServiceUnavailable => f.write_str("Services are unavailable"),
            Self::NotFound => f.write_str("Server did not find the requested profile"),
            Self::Client { message, .. } => f.write_str(message),
        }
    }
}

impl std::error::Error for ProfileError {}

pub struct MinecraftServicesDiscoveryService<F> {
    discovery: F,
    services_key_set_enabled: bool,
}

impl<F: Fn() -> DiscoveryResponse> MinecraftServicesDiscoveryService<F> {
    pub fn new(discovery: F, services_key_set_enabled: bool) -> Self {
        Self {
            discovery,
            services_key_set_enabled,
        }
    }

    pub fn get_endpoint(&self, service: Service, key: &str) -> Result<Endpoint, ProfileError> {
        let DiscoveryResponse::Online(mut services) = (self.discovery)() else {
            return Err(ProfileError::ServiceUnavailable);
        };
        services
            .remove(&service)
            .and_then(|mut endpoints| endpoints.remove(key))
            .ok_or(ProfileError::ServiceUnavailable)
    }

    pub fn get_url(&self, service: Service, key: &str) -> Result<String, ProfileError> {
        self.get_endpoint(service, key).map(|endpoint| endpoint.uri)
    }

    pub fn get_valid_uris(&self, service: Service, key: &str) -> Result<Vec<String>, ProfileError> {
        self.get_endpoint(service, key)
            .map(|endpoint| endpoint.valid_uris)
    }

    pub fn is_allowed_texture_domain(&self, url: &str) -> Result<bool, ProfileError> {
        Ok(self
            .get_valid_uris(Service::Profiles, "getTexture")?
            .iter()
            .any(|uri| url.starts_with(&uri.replace("{textureId}", ""))))
    }

    pub fn services_key_set<K: Default>(
        &self,
        get: impl FnOnce(&str) -> Result<K, ProfileError>,
    ) -> Result<K, ProfileError> {
        if self.services_key_set_enabled {
            get(&self.get_url(Service::Authentication, "getPublicKeys")?)
        } else {
            Ok(K::default())
        }
    }

    pub fn session_service<T>(&self, create: impl FnOnce(&Self) -> T) -> T {
        create(self)
    }

    pub fn user_api_service<T>(
        &self,
        access_token: &str,
        create: impl FnOnce(&Self, &str) -> T,
    ) -> T {
        create(self, access_token)
    }

    pub fn friends_service<T>(
        &self,
        access_token: &str,
        create: impl FnOnce(&Self, &str) -> T,
    ) -> T {
        create(self, access_token)
    }

    pub fn profile_repository<T>(
        &self,
        transport: T,
    ) -> MinecraftServicesProfileRepository<'_, F, T> {
        MinecraftServicesProfileRepository {
            discovery: self,
            transport,
        }
    }
}

impl MinecraftServicesDiscoveryService<fn() -> DiscoveryResponse> {
    pub fn offline() -> Self {
        Self::new(|| DiscoveryResponse::Offline, false)
    }

    /// Starts discovery immediately. The first lookup waits for the initial
    /// attempt, and subsequent lookups read the cached response during refresh.
    pub fn with_discovery_fetch(
        environment: Option<&str>,
        configured_host: Option<&str>,
        services_key_set_enabled: bool,
        mut fetch: impl FnMut(&str) -> Result<Option<String>, ProfileError> + Send + 'static,
    ) -> io::Result<MinecraftServicesDiscoveryService<impl Fn() -> DiscoveryResponse + Send + Sync>>
    {
        let url = discovery_url(environment, configured_host).to_owned();
        let state = Arc::new((Mutex::new(CacheState::default()), Condvar::new()));
        let worker_state = Arc::clone(&state);
        let (stop, stopped) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("Minecraft Services Discovery".into())
            .spawn(move || {
                let (state, ready) = &*worker_state;
                loop {
                    let response = catch_unwind(AssertUnwindSafe(|| fetch(&url)))
                        .ok()
                        .and_then(Result::ok)
                        .flatten()
                        .and_then(|body| DiscoveryResponse::from_json(&body).ok().flatten());
                    let delay = state.lock().unwrap().record(Instant::now(), response);
                    ready.notify_all();
                    if stopped.recv_timeout(delay) != Err(mpsc::RecvTimeoutError::Timeout) {
                        break;
                    }
                }
            })?;
        drop(worker);
        let supplier = BackgroundDiscovery { state, _stop: stop };
        Ok(MinecraftServicesDiscoveryService::new(
            move || supplier.response(),
            services_key_set_enabled,
        ))
    }
}

struct BackgroundDiscovery {
    state: Arc<(Mutex<CacheState>, Condvar)>,
    // Dropping the service disconnects the receiver and wakes the refresh worker.
    _stop: mpsc::Sender<()>,
}

impl BackgroundDiscovery {
    fn response(&self) -> DiscoveryResponse {
        let (state, ready) = &*self.state;
        ready
            .wait_while(state.lock().unwrap(), |state| state.next_attempt.is_none())
            .unwrap()
            .response
            .clone()
            .unwrap_or_default()
    }
}

/// Retains the last successful response and applies Authlib's refresh cadence.
/// Before the first success, the retry delay doubles up to 64 minutes.
#[derive(Default)]
pub struct DiscoveryCache {
    state: Mutex<CacheState>,
}

#[derive(Default)]
struct CacheState {
    response: Option<DiscoveryResponse>,
    next_attempt: Option<Instant>,
    backoff: u32,
}

impl CacheState {
    fn record(&mut self, now: Instant, response: Option<DiscoveryResponse>) -> Duration {
        if let Some(response) = response {
            self.response = Some(response);
            self.backoff = 0;
        }
        let delay = if self.response.is_some() {
            DISCOVERY_REFRESH
        } else {
            let delay = DISCOVERY_RETRY * (1 << self.backoff);
            self.backoff = (self.backoff + 1).min(6);
            delay
        };
        self.next_attempt = now.checked_add(delay);
        delay
    }
}

impl DiscoveryCache {
    pub fn refresh(
        &self,
        now: Instant,
        get: impl FnOnce() -> Result<Option<DiscoveryResponse>, ProfileError>,
    ) -> DiscoveryResponse {
        let mut state = self.state.lock().unwrap();
        if state.next_attempt.is_some_and(|deadline| now < deadline) {
            return state.response.clone().unwrap_or_default();
        }
        state.record(now, get().ok().flatten());
        state.response.clone().unwrap_or_default()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NameAndId {
    pub name: String,
    pub id: [u8; 16],
}

pub trait ProfileTransport {
    fn post_names(
        &self,
        uri: &str,
        names: &[String],
    ) -> Result<Option<Vec<NameAndId>>, ProfileError>;
    fn get_name(&self, uri: &str) -> Result<Option<NameAndId>, ProfileError>;
}

pub trait ProfileLookupCallback {
    fn succeeded(&mut self, profile: NameAndId);
    fn failed(&mut self, name: &str, error: ProfileError);
}

pub struct MinecraftServicesProfileRepository<'a, F, T> {
    discovery: &'a MinecraftServicesDiscoveryService<F>,
    transport: T,
}

impl<F: Fn() -> DiscoveryResponse, T: ProfileTransport>
    MinecraftServicesProfileRepository<'_, F, T>
{
    pub fn find_profiles_by_names(
        &self,
        names: &[&str],
        callback: &mut impl ProfileLookupCallback,
    ) {
        self.find_profiles_with_delay(names, callback, std::thread::sleep);
    }

    pub fn find_profiles_with_delay(
        &self,
        names: &[&str],
        callback: &mut impl ProfileLookupCallback,
        mut sleep: impl FnMut(Duration),
    ) {
        let mut seen = HashSet::new();
        let requests: Vec<_> = names
            .iter()
            .copied()
            .filter(|name| is_reasonable_player_name(name) && seen.insert(*name))
            .collect();
        let mut has_requested = false;
        for request in requests.chunks(PROFILE_PAGE_SIZE) {
            let normalized: Vec<_> = request.iter().map(|name| name.to_lowercase()).collect();
            for attempt in 1..=MAX_PROFILE_ATTEMPTS {
                match self
                    .discovery
                    .get_url(Service::Profiles, "getManyByName")
                    .and_then(|uri| self.transport.post_names(&uri, &normalized))
                {
                    Ok(results) => {
                        let mut received = HashSet::new();
                        for profile in results.into_iter().flatten() {
                            received.insert(profile.name.to_lowercase());
                            callback.succeeded(profile);
                        }
                        for (name, normalized) in request.iter().zip(&normalized) {
                            if !received.contains(normalized) {
                                callback.failed(name, ProfileError::NotFound);
                            }
                        }
                        if has_requested {
                            sleep(PAGE_DELAY);
                        }
                        has_requested = true;
                        break;
                    }
                    Err(error) if attempt == MAX_PROFILE_ATTEMPTS => {
                        for name in request {
                            callback.failed(name, error.clone());
                        }
                    }
                    // Authlib applies the same fixed retry delay to all client
                    // errors, including HTTP 429.
                    Err(_) => sleep(FAILURE_DELAY),
                }
            }
        }
    }

    pub fn find_profile_by_name(
        &self,
        name: &str,
        debug: bool,
        mut warn: impl FnMut(&str),
    ) -> Option<NameAndId> {
        if !is_reasonable_player_name(name) {
            return None;
        }
        let result = self
            .discovery
            .get_url(Service::Profiles, "getByName")
            .and_then(|uri| {
                self.transport
                    .get_name(&uri.replace("{name}", &name.to_lowercase()))
            });
        match result {
            Ok(profile) => profile,
            Err(error) => {
                let message = format!("Couldn't find profile with name: {name}");
                if debug {
                    match &error {
                        ProfileError::Client {
                            status: Some(status),
                            message: detail,
                        } => warn(&format!("{message}. Received status {status} - {detail}")),
                        _ => warn(&format!("{message}: {error}")),
                    }
                } else {
                    warn(&message);
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Calls {
        found: Vec<NameAndId>,
        failed: Vec<(String, ProfileError)>,
    }

    impl ProfileLookupCallback for Calls {
        fn succeeded(&mut self, profile: NameAndId) {
            self.found.push(profile);
        }

        fn failed(&mut self, name: &str, error: ProfileError) {
            self.failed.push((name.into(), error));
        }
    }

    fn discovery() -> DiscoveryResponse {
        let endpoint = |uri: &str, valid_uris: Vec<String>| Endpoint {
            uri: uri.into(),
            valid_uris,
        };
        DiscoveryResponse::Online(BTreeMap::from([(
            Service::Profiles,
            BTreeMap::from([
                (
                    "getTexture".into(),
                    endpoint(
                        "textures",
                        vec!["https://textures.example/{textureId}".into()],
                    ),
                ),
                ("getByName".into(), endpoint("/name/{name}", vec![])),
                ("getManyByName".into(), endpoint("/names", vec![])),
            ]),
        )]))
    }

    #[test]
    fn discovery_handles_offline_and_refresh() {
        let service = MinecraftServicesDiscoveryService::new(discovery, true);
        assert_eq!(
            service.is_allowed_texture_domain("https://textures.example/123"),
            Ok(true)
        );
        assert_eq!(
            service.is_allowed_texture_domain("https://textures.example.org/123"),
            Ok(false)
        );
        let offline = MinecraftServicesDiscoveryService::offline();
        assert_eq!(
            offline.get_url(Service::Profiles, "getByName"),
            Err(ProfileError::ServiceUnavailable)
        );
        assert_eq!(
            offline.services_key_set::<Vec<String>>(|_| panic!("offline key fetch")),
            Ok(vec![])
        );
        let cache = DiscoveryCache::default();
        let now = Instant::now();
        assert_eq!(discovery_url(None, None), PRODUCTION_DISCOVERY_URL);
        assert_eq!(discovery_url(Some("STAGING"), None), STAGING_DISCOVERY_URL);
        assert_eq!(cache.refresh(now, || Ok(None)), DiscoveryResponse::Offline);
        assert_eq!(
            cache.refresh(now + DISCOVERY_RETRY, || Ok(None)),
            DiscoveryResponse::Offline
        );
        assert_eq!(
            cache.refresh(now + DISCOVERY_RETRY * 2, || panic!("early retry")),
            DiscoveryResponse::Offline
        );
        let ready = now + DISCOVERY_RETRY * 3;
        assert_eq!(cache.refresh(ready, || Ok(Some(discovery()))), discovery());
        assert_eq!(
            cache.refresh(ready, || panic!("early refresh")),
            discovery()
        );
        let stale = ready + DISCOVERY_REFRESH;
        assert_eq!(
            cache.refresh(stale, || Err(ProfileError::ServiceUnavailable)),
            discovery()
        );
        assert_eq!(
            cache.refresh(stale + DISCOVERY_RETRY, || panic!("early stale refresh")),
            discovery()
        );
    }

    #[test]
    fn repository_retries_and_reports_original_missing_name() {
        struct Transport(Cell<u32>);
        impl ProfileTransport for Transport {
            fn post_names(
                &self,
                uri: &str,
                names: &[String],
            ) -> Result<Option<Vec<NameAndId>>, ProfileError> {
                assert_eq!(uri, "/names");
                assert_eq!(names, ["steve", "missing"]);
                let count = self.0.get();
                self.0.set(count + 1);
                if count < 2 {
                    return Err(ProfileError::ServiceUnavailable);
                }
                Ok(Some(vec![NameAndId {
                    name: "Steve".into(),
                    id: [7; 16],
                }]))
            }
            fn get_name(&self, uri: &str) -> Result<Option<NameAndId>, ProfileError> {
                assert_eq!(uri, "/name/steve");
                Err(ProfileError::Client {
                    status: Some(404),
                    message: "absent".into(),
                })
            }
        }
        let service = MinecraftServicesDiscoveryService::new(discovery, true);
        let repository = service.profile_repository(Transport(Cell::new(0)));
        let mut calls = Calls::default();
        let mut delays = Vec::new();
        repository.find_profiles_with_delay(
            &["Steve", "", "Missing", "Steve"],
            &mut calls,
            |delay| delays.push(delay),
        );
        assert_eq!(delays, [FAILURE_DELAY, FAILURE_DELAY]);
        assert_eq!(calls.found[0].id, [7; 16]);
        assert_eq!(calls.failed, [("Missing".into(), ProfileError::NotFound)]);
        assert!(
            repository
                .find_profile_by_name("STEVE", true, |warning| assert!(
                    warning.contains("404 - absent")
                ))
                .is_none()
        );
    }

    #[test]
    fn discovery_decodes_service_maps_and_nullable_endpoint_fields() {
        let body = r#"{
            "environment": "prod",
            "product": "minecraft",
            "discovery": {
                "authentication": { "endpoints": {
                    "getPublicKeys": { "uri": "https://auth.example/keys" }
                }},
                "profiles": { "endpoints": {
                    "getByName": { "uri": "https://profiles.example/{name}", "validUris": null },
                    "getTexture": { "uri": "https://example/{textureId}", "validUris": [
                        "https://textures.example/{textureId}",
                        "https://cdn.example/{textureId}"
                    ]},
                    "missingUri": { "uri": null },
                    "missingEndpoint": null
                }},
                "session": { "endpoints": { "lookup": { "uri": "session" } } },
                "player": { "endpoints": { "lookup": { "uri": "player" } } },
                "telemetry": { "endpoints": { "lookup": { "uri": "telemetry" } } }
            }
        }"#;
        let response = DiscoveryResponse::from_json(body).unwrap().unwrap();
        let service = MinecraftServicesDiscoveryService::new(|| response.clone(), true);
        assert_eq!(
            service
                .services_key_set(|uri| Ok(uri.to_owned()))
                .as_deref(),
            Ok("https://auth.example/keys")
        );
        for (kind, uri) in [
            (Service::Session, "session"),
            (Service::Player, "player"),
            (Service::Telemetry, "telemetry"),
        ] {
            assert_eq!(service.get_url(kind, "lookup").as_deref(), Ok(uri));
        }
        assert_eq!(
            service.get_valid_uris(Service::Profiles, "getByName"),
            Ok(vec![])
        );
        assert_eq!(
            service.is_allowed_texture_domain("https://cdn.example/abc"),
            Ok(true)
        );
        assert_eq!(
            service.is_allowed_texture_domain("https://cdn.example.attacker/abc"),
            Ok(false)
        );
        for key in ["getbyname", "missingUri", "missingEndpoint", "missing"] {
            assert_eq!(
                service.get_endpoint(Service::Profiles, key),
                Err(ProfileError::ServiceUnavailable)
            );
        }
        assert_eq!(DiscoveryResponse::from_json("null").unwrap(), None);
        assert_eq!(DiscoveryResponse::from_json("").unwrap(), None);
        assert_eq!(
            DiscoveryResponse::from_json(r#"{"environment":"offline"}"#).unwrap(),
            Some(DiscoveryResponse::Offline)
        );
        assert!(DiscoveryResponse::from_json("{").is_err());
    }

    #[test]
    fn discovery_fetch_uses_environment_and_falls_back_on_invalid_body() {
        let (requested, urls) = mpsc::channel();
        let service = MinecraftServicesDiscoveryService::with_discovery_fetch(
            Some("unknown"),
            Some("https://custom.example/discover"),
            false,
            move |url| {
                requested.send(url.to_owned()).unwrap();
                Ok(Some(
                    r#"{"discovery":{"profiles":{"endpoints":{"test":{"uri":"example"}}}}}"#.into(),
                ))
            },
        )
        .unwrap();
        assert_eq!(
            service.get_url(Service::Profiles, "test").as_deref(),
            Ok("example")
        );
        assert_eq!(urls.try_recv().unwrap(), "https://custom.example/discover");
        assert!(urls.try_recv().is_err());
        assert_eq!(
            service.services_key_set::<String>(|_| panic!("disabled")),
            Ok(String::new())
        );

        let (requested, urls) = mpsc::channel();
        let invalid = MinecraftServicesDiscoveryService::with_discovery_fetch(
            Some("prod"),
            Some("https://ignored.example"),
            true,
            move |url| {
                requested.send(url.to_owned()).unwrap();
                Ok(Some("{".to_owned()))
            },
        )
        .unwrap();
        assert_eq!(
            invalid.get_url(Service::Profiles, "test"),
            Err(ProfileError::ServiceUnavailable)
        );
        assert_eq!(urls.try_recv().unwrap(), PRODUCTION_DISCOVERY_URL);
    }

    #[test]
    fn discovery_retry_caps_and_explicit_offline_uses_refresh_interval() {
        let cache = DiscoveryCache::default();
        let mut now = Instant::now();
        for minutes in [1, 2, 4, 8, 16, 32, 64, 64] {
            assert_eq!(
                cache.refresh(now, || Err(ProfileError::ServiceUnavailable)),
                DiscoveryResponse::Offline
            );
            let deadline = now + DISCOVERY_RETRY * minutes;
            assert_eq!(
                cache.refresh(deadline - Duration::from_millis(1), || panic!(
                    "early lookup"
                )),
                DiscoveryResponse::Offline
            );
            now = deadline;
        }
        assert_eq!(
            cache.refresh(now, || Ok(Some(DiscoveryResponse::Offline))),
            DiscoveryResponse::Offline
        );
        assert_eq!(
            cache.refresh(now + DISCOVERY_RETRY, || panic!(
                "offline was a real response"
            )),
            DiscoveryResponse::Offline
        );
        assert_eq!(
            cache.refresh(now + DISCOVERY_REFRESH, || Ok(Some(discovery()))),
            discovery()
        );
    }

    #[test]
    fn repository_batches_reports_each_original_and_preserves_paper_delays() {
        #[derive(Default)]
        struct Transport(RefCell<Vec<Vec<String>>>);
        impl ProfileTransport for &Transport {
            fn post_names(
                &self,
                uri: &str,
                names: &[String],
            ) -> Result<Option<Vec<NameAndId>>, ProfileError> {
                assert_eq!(uri, "/names");
                self.0.borrow_mut().push(names.to_vec());
                Ok(None)
            }

            fn get_name(&self, _: &str) -> Result<Option<NameAndId>, ProfileError> {
                panic!("invalid name reached transport")
            }
        }
        let transport = Transport::default();
        let service = MinecraftServicesDiscoveryService::new(discovery, true);
        let repository = service.profile_repository(&transport);
        let names = [
            "Alpha",
            "ALPHA",
            "Alpha",
            "",
            "white space",
            "slash/name",
            "nonASCIIé",
            "TooLong1234567890",
            ".Bedrock",
            "Beta",
            "Gamma",
            "Delta",
            "Epsilon",
            "Zeta",
            "Eta",
            "Theta",
            "Iota",
            "Kappa",
        ];
        let mut calls = Calls::default();
        let mut delays = Vec::new();
        repository.find_profiles_with_delay(&names, &mut calls, |delay| delays.push(delay));
        let requests = transport.0.borrow();
        assert_eq!(
            requests[0],
            [
                "alpha", "alpha", ".bedrock", "beta", "gamma", "delta", "epsilon", "zeta", "eta",
                "theta"
            ]
        );
        assert_eq!(requests[1], ["iota", "kappa"]);
        assert_eq!(requests.len(), 2);
        assert_eq!(delays, [PAGE_DELAY]);
        assert!(calls.found.is_empty());
        assert_eq!(
            calls.failed,
            [
                "Alpha", "ALPHA", ".Bedrock", "Beta", "Gamma", "Delta", "Epsilon", "Zeta", "Eta",
                "Theta", "Iota", "Kappa",
            ]
            .map(|name| (name.to_owned(), ProfileError::NotFound))
        );
        for name in ["", " ", "slash/name", "nonASCIIé", "TooLong1234567890"] {
            assert_eq!(
                repository.find_profile_by_name(name, true, |_| panic!("invalid name logged")),
                None
            );
        }
    }

    #[test]
    fn repository_retries_429_with_fresh_discovery_and_resets_per_page() {
        #[derive(Default)]
        struct Transport(Cell<usize>);
        impl ProfileTransport for &Transport {
            fn post_names(
                &self,
                uri: &str,
                names: &[String],
            ) -> Result<Option<Vec<NameAndId>>, ProfileError> {
                let call = self.0.get() + 1;
                self.0.set(call);
                assert_eq!(uri, format!("/names/{call}"));
                if call < 4 {
                    assert_eq!(names.len(), PROFILE_PAGE_SIZE);
                    return Err(ProfileError::Client {
                        status: Some(429),
                        message: format!("rate limited {call}"),
                    });
                }
                assert_eq!(names, ["k"]);
                Ok(Some(vec![NameAndId {
                    name: "K".into(),
                    id: [3; 16],
                }]))
            }

            fn get_name(&self, _: &str) -> Result<Option<NameAndId>, ProfileError> {
                unreachable!()
            }
        }

        let transport = Transport::default();
        let discoveries = Cell::new(0);
        let service = MinecraftServicesDiscoveryService::new(
            || {
                let next = discoveries.get() + 1;
                discoveries.set(next);
                DiscoveryResponse::Online(BTreeMap::from([(
                    Service::Profiles,
                    BTreeMap::from([(
                        "getManyByName".into(),
                        Endpoint {
                            uri: format!("/names/{next}"),
                            valid_uris: vec![],
                        },
                    )]),
                )]))
            },
            true,
        );
        let mut calls = Calls::default();
        let mut delays = Vec::new();
        service
            .profile_repository(&transport)
            .find_profiles_with_delay(
                &["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K"],
                &mut calls,
                |delay| delays.push(delay),
            );
        assert_eq!(discoveries.get(), 4);
        assert_eq!(delays, [FAILURE_DELAY, FAILURE_DELAY]);
        assert_eq!(
            calls.found,
            [NameAndId {
                name: "K".into(),
                id: [3; 16]
            }]
        );
        assert_eq!(calls.failed.len(), PROFILE_PAGE_SIZE);
        for (name, (reported, error)) in ('A'..='J').zip(calls.failed) {
            assert_eq!(name.to_string(), reported);
            assert_eq!(
                error,
                ProfileError::Client {
                    status: Some(429),
                    message: "rate limited 3".into(),
                }
            );
        }
    }

    #[test]
    fn repository_matches_case_variants_and_keeps_single_lookup_errors_quiet() {
        struct Transport;
        impl ProfileTransport for Transport {
            fn post_names(
                &self,
                uri: &str,
                names: &[String],
            ) -> Result<Option<Vec<NameAndId>>, ProfileError> {
                assert_eq!(uri, "/names");
                assert_eq!(names, ["steve", "steve"]);
                Ok(Some(vec![NameAndId {
                    name: "StEvE".into(),
                    id: [1; 16],
                }]))
            }

            fn get_name(&self, uri: &str) -> Result<Option<NameAndId>, ProfileError> {
                match uri {
                    "/name/steve" => Ok(None),
                    "/name/alex" => Err(ProfileError::Client {
                        status: Some(429),
                        message: "server detail".into(),
                    }),
                    _ => panic!("unexpected endpoint {uri}"),
                }
            }
        }

        let service = MinecraftServicesDiscoveryService::new(discovery, true);
        let repository = service.profile_repository(Transport);
        let mut calls = Calls::default();
        repository.find_profiles_with_delay(&["Steve", "STEVE", "Steve"], &mut calls, |_| {
            panic!("one successful page should not sleep")
        });
        assert_eq!(calls.found[0].name, "StEvE");
        assert!(calls.failed.is_empty());
        let mut warnings = Vec::new();
        assert_eq!(
            repository
                .find_profile_by_name("STeve", true, |warning| warnings.push(warning.to_owned())),
            None
        );
        assert!(warnings.is_empty());
        assert_eq!(
            repository
                .find_profile_by_name("Alex", false, |warning| warnings.push(warning.to_owned())),
            None
        );
        assert_eq!(warnings, ["Couldn't find profile with name: Alex"]);
    }
}
