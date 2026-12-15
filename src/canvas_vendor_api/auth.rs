//! Minecraft services discovery and profile lookup with injectable transport.
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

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
        let DiscoveryResponse::Online(services) = (self.discovery)() else {
            return Err(ProfileError::ServiceUnavailable);
        };
        services
            .get(&service)
            .and_then(|endpoints| endpoints.get(key))
            .cloned()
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
        if let Ok(Some(response)) = get() {
            state.response = Some(response);
            state.backoff = 0;
        }
        let delay = if state.response.is_some() {
            DISCOVERY_REFRESH
        } else {
            let delay = DISCOVERY_RETRY * (1 << state.backoff);
            state.backoff = (state.backoff + 1).min(6);
            delay
        };
        state.next_attempt = now.checked_add(delay);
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
            .filter(|name| !name.is_empty() && seen.insert(*name))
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
    use std::cell::Cell;

    fn discovery() -> DiscoveryResponse {
        let endpoint = |uri: &str, valid_uris| Endpoint {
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
}
