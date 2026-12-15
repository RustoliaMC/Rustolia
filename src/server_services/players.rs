//! Player identities, profile resolution, and legacy account migration.

pub(super) mod conversion;
mod date;

pub use conversion::OldUsersConverter;
pub(super) use date::CivilTime;

use super::core::unix_millis;
use crate::protocol::{Profile, online::ProfileProperty};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::{
    collections::HashMap,
    fs,
    hash::Hash,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

pub type PlayerId = [u8; 16];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NameAndId {
    #[serde(with = "uuid_string")]
    pub id: PlayerId,
    pub name: String,
}

impl NameAndId {
    pub fn from_json(object: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            id: parse_uuid(object.get("uuid")?.as_str()?)?,
            name: object.get("name")?.as_str()?.to_owned(),
        })
    }

    pub fn append_to(&self, object: &mut Map<String, Value>) {
        object.insert("uuid".into(), format_uuid(self.id).into());
        object.insert("name".into(), self.name.clone().into());
    }

    pub fn create_offline(name: &str) -> Self {
        if let Ok(profile) = Profile::offline(name) {
            return profile.into();
        }
        // Legacy lists accept names outside the login protocol's player-name grammar.
        let mut id = md5::compute(format!("OfflinePlayer:{name}")).0;
        id[6] = (id[6] & 0x0f) | 0x30;
        id[8] = (id[8] & 0x3f) | 0x80;
        Self {
            id,
            name: name.into(),
        }
    }

    pub fn to_uncompleted_game_profile(&self) -> Profile {
        Profile {
            id: self.id,
            name: self.name.clone(),
        }
    }
}

impl From<Profile> for NameAndId {
    fn from(profile: Profile) -> Self {
        Self {
            id: profile.id,
            name: profile.name,
        }
    }
}

impl From<&NameAndId> for crate::jsonrpc::api::PlayerDto {
    fn from(profile: &NameAndId) -> Self {
        Self {
            id: Some(format_uuid(profile.id)),
            name: Some(profile.name.clone()),
        }
    }
}

pub fn format_uuid(id: PlayerId) -> String {
    let hex = format!("{:032x}", u128::from_be_bytes(id));
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub fn parse_uuid(text: &str) -> Option<PlayerId> {
    // UUID.fromString also accepts abbreviated hexadecimal groups.
    if text.len() > 36 {
        return None;
    }
    let mut id = 0u128;
    let mut groups = text.split('-');
    for width in [32, 16, 16, 16, 48] {
        let group = groups.next()?;
        if group.is_empty() || !group.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let value = u128::from_str_radix(group, 16).ok()?;
        id = (id << width) | (value & ((1u128 << width) - 1));
    }
    groups.next().is_none().then_some(id.to_be_bytes())
}

mod uuid_string {
    use super::*;
    pub(super) fn serialize<S: Serializer>(
        id: &PlayerId,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format_uuid(*id))
    }
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<PlayerId, D::Error> {
        parse_uuid(&String::deserialize(deserializer)?)
            .ok_or_else(|| serde::de::Error::custom("invalid UUID"))
    }
}

pub trait ProfileRepository: Send + Sync {
    fn find_by_name(&self, name: &str) -> io::Result<Option<NameAndId>>;
}
impl<F: Fn(&str) -> io::Result<Option<NameAndId>> + Send + Sync> ProfileRepository for F {
    fn find_by_name(&self, name: &str) -> io::Result<Option<NameAndId>> {
        self(name)
    }
}

pub struct UserCacheConfig {
    pub file: PathBuf,
    pub proxy_online_mode: bool,
    pub resolve_offline_users: bool,
    pub save_on_stop_only: bool,
    pub cap: usize,
    /// Server time-zone offset in minutes at the specified Unix second.
    pub utc_offset_at: fn(i64) -> i32,
}
impl UserCacheConfig {
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self {
            file: file.into(),
            proxy_online_mode: false,
            resolve_offline_users: true,
            save_on_stop_only: false,
            cap: 1000,
            utc_offset_at: |_| 0,
        }
    }
}

#[derive(Clone)]
struct GameProfileInfo {
    profile: NameAndId,
    expires_ms: i128,
    last_access: u64,
}

#[derive(Default)]
struct CacheState {
    by_name: HashMap<String, PlayerId>,
    by_id: HashMap<PlayerId, GameProfileInfo>,
    operation: u64,
}

impl CacheState {
    fn insert(&mut self, profile: NameAndId, expires_ms: i128) {
        let name = profile.name.to_lowercase();
        let id = profile.id;
        if let Some(previous) = self.by_id.get(&id) {
            let previous_name = previous.profile.name.to_lowercase();
            if previous_name != name && self.by_name.get(&previous_name) == Some(&id) {
                self.by_name.remove(&previous_name);
            }
        }
        self.operation += 1;
        self.by_name.insert(name, id);
        self.by_id.insert(
            id,
            GameProfileInfo {
                profile,
                expires_ms,
                last_access: self.operation,
            },
        );
    }

    fn get_id(&mut self, id: PlayerId) -> Option<NameAndId> {
        let entry = self.by_id.get_mut(&id)?;
        self.operation += 1;
        entry.last_access = self.operation;
        Some(entry.profile.clone())
    }

    fn get_name(
        &mut self,
        name: &str,
        expiration_check: Option<i128>,
    ) -> (Option<NameAndId>, bool) {
        let Some(&id) = self.by_name.get(name) else {
            return (None, false);
        };
        if expiration_check.is_some_and(|now| now >= self.by_id[&id].expires_ms) {
            self.by_name.remove(name);
            self.by_id.remove(&id);
            return (None, true);
        }
        (self.get_id(id), false)
    }
}

pub struct CachedUserNameToIdResolver {
    repository: Arc<dyn ProfileRepository>,
    config: UserCacheConfig,
    state: Mutex<CacheState>,
    lookup: Mutex<()>,
    save_lock: Mutex<()>,
    offline: std::sync::atomic::AtomicBool,
}

impl CachedUserNameToIdResolver {
    pub fn open(
        repository: Arc<dyn ProfileRepository>,
        config: UserCacheConfig,
    ) -> io::Result<Self> {
        let mut state = CacheState::default();
        match fs::read(&config.file) {
            Ok(contents) => match serde_json::from_slice::<Option<Vec<Value>>>(&contents) {
                Ok(Some(rows)) => {
                    for row in rows.into_iter().rev() {
                        if let Some(row) = row.as_object()
                            && let Some(profile) = NameAndId::from_json(row)
                            && let Some(seconds) = row
                                .get("expiresOn")
                                .and_then(Value::as_str)
                                .and_then(CivilTime::parse_seconds)
                        {
                            state.insert(profile, i128::from(seconds) * 1000);
                        }
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    fs::remove_file(&config.file)?;
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(Self {
            repository,
            state: Mutex::new(state),
            lookup: Mutex::new(()),
            save_lock: Mutex::new(()),
            offline: config.resolve_offline_users.into(),
            config,
        })
    }

    pub fn resolve_offline_users(&self, value: bool) {
        self.offline
            .store(value, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn add(&self, profile: NameAndId) -> io::Result<()> {
        self.add_at(profile, SystemTime::now())
    }
    pub fn add_at(&self, profile: NameAndId, now: SystemTime) -> io::Result<()> {
        let millis = unix_millis(now);
        let seconds = millis.div_euclid(1000) as i64;
        let local = CivilTime::from_seconds(seconds, (self.config.utc_offset_at)(seconds));
        let expires = local.next_month().seconds_at(self.config.utc_offset_at);
        self.state.lock().unwrap().insert(
            profile,
            i128::from(expires) * 1000 + millis.rem_euclid(1000),
        );
        self.save_if_enabled()
    }

    pub fn get_if_cached(&self, name: &str) -> Option<NameAndId> {
        self.state
            .lock()
            .unwrap()
            .get_name(&name.to_lowercase(), None)
            .0
    }

    pub fn get_by_id(&self, id: PlayerId) -> Option<NameAndId> {
        self.state.lock().unwrap().get_id(id)
    }

    pub fn get(&self, name: &str) -> io::Result<Option<NameAndId>> {
        self.get_at(name, SystemTime::now())
    }
    pub fn get_at(&self, name: &str, now: SystemTime) -> io::Result<Option<NameAndId>> {
        let key = name.to_lowercase();
        let (profile, expired) = self
            .state
            .lock()
            .unwrap()
            .get_name(&key, Some(unix_millis(now)));
        if profile.is_some() {
            return Ok(profile);
        }
        let _lookup = self.lookup.lock().unwrap();
        let (profile, expired_during_lookup) = self
            .state
            .lock()
            .unwrap()
            .get_name(&key, Some(unix_millis(now)));
        if profile.is_some() {
            return Ok(profile);
        }
        let profile =
            if self.config.proxy_online_mode && valid_player_name(name) && !name.is_empty() {
                self.repository.find_by_name(name)?
            } else if !self.config.proxy_online_mode
                && self.offline.load(std::sync::atomic::Ordering::Relaxed)
            {
                Some(NameAndId::create_offline(name))
            } else {
                None
            };
        if let Some(profile) = &profile {
            self.add_at(profile.clone(), now)?;
        } else if expired || expired_during_lookup {
            self.save_if_enabled()?;
        }
        Ok(profile)
    }

    fn save_if_enabled(&self) -> io::Result<()> {
        if self.config.save_on_stop_only {
            Ok(())
        } else {
            self.save()
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let _save = self.save_lock.lock().unwrap();
        let mut entries: Vec<_> = self.state.lock().unwrap().by_id.values().cloned().collect();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.last_access));
        let rows: Vec<_> = entries
            .into_iter()
            .take(self.config.cap)
            .map(|entry| {
                let mut row = Map::new();
                entry.profile.append_to(&mut row);
                let seconds = entry.expires_ms.div_euclid(1000) as i64;
                let local = CivilTime::from_seconds(seconds, (self.config.utc_offset_at)(seconds));
                row.insert("expiresOn".into(), local.to_string().into());
                row
            })
            .collect();
        write_atomic(&self.config.file, &serde_json::to_vec(&rows)?)
    }
}

fn valid_player_name(name: &str) -> bool {
    name.len() <= 16 && name.bytes().all(|byte| (33..=126).contains(&byte))
}

pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|failure| failure.error)?;
    Ok(())
}

#[derive(Clone, Debug)]
pub struct ResolvedProfile {
    pub identity: NameAndId,
    pub properties: Vec<ProfileProperty>,
}
pub trait SessionService: Send + Sync {
    fn fetch_profile(&self, id: PlayerId, signed: bool) -> io::Result<Option<ResolvedProfile>>;
}
pub enum ProfileKey<'a> {
    Name(&'a str),
    Id(PlayerId),
}

pub trait ProfileResolver {
    fn fetch_by_name(&self, name: &str) -> io::Result<Option<Arc<ResolvedProfile>>>;
    fn fetch_by_id(&self, id: PlayerId) -> io::Result<Option<Arc<ResolvedProfile>>>;
    fn fetch_by_name_or_id(
        &self,
        target: ProfileKey<'_>,
    ) -> io::Result<Option<Arc<ResolvedProfile>>> {
        match target {
            ProfileKey::Name(name) => self.fetch_by_name(name),
            ProfileKey::Id(id) => self.fetch_by_id(id),
        }
    }
}

type ProfileLookups<K> = Mutex<HashMap<K, (Instant, Option<Arc<ResolvedProfile>>)>>;
type FilledProfileSink = dyn Fn(&ResolvedProfile) + Send + Sync;

pub struct CachedProfileResolver {
    session: Arc<dyn SessionService>,
    names: Arc<CachedUserNameToIdResolver>,
    by_id: ProfileLookups<PlayerId>,
    by_name: ProfileLookups<String>,
    on_fill: Option<Arc<FilledProfileSink>>,
}

impl CachedProfileResolver {
    pub fn new(session: Arc<dyn SessionService>, names: Arc<CachedUserNameToIdResolver>) -> Self {
        Self {
            session,
            names,
            by_id: Mutex::default(),
            by_name: Mutex::default(),
            on_fill: None,
        }
    }

    pub fn set_filled_profile_sink(
        &mut self,
        sink: impl Fn(&ResolvedProfile) + Send + Sync + 'static,
    ) {
        self.on_fill = Some(Arc::new(sink));
    }

    fn cached<K: Eq + Hash + Clone>(
        cache: &ProfileLookups<K>,
        key: K,
        load: impl FnOnce() -> io::Result<Option<Arc<ResolvedProfile>>>,
    ) -> io::Result<Option<Arc<ResolvedProfile>>> {
        let mut values = cache.lock().unwrap();
        let now = Instant::now();
        values.retain(|_, (accessed, _)| now.duration_since(*accessed) < Duration::from_secs(600));
        if let Some((accessed, result)) = values.get_mut(&key) {
            *accessed = now;
            return Ok(result.clone());
        }
        let result = load()?;
        if values.len() == 256
            && let Some(key) = values
                .iter()
                .min_by_key(|(_, (accessed, _))| *accessed)
                .map(|(key, _)| key.clone())
        {
            values.remove(&key);
        }
        values.insert(key, (Instant::now(), result.clone()));
        Ok(result)
    }
}
impl ProfileResolver for CachedProfileResolver {
    fn fetch_by_name(&self, name: &str) -> io::Result<Option<Arc<ResolvedProfile>>> {
        if !valid_player_name(name) {
            return Ok(None);
        }
        Self::cached(&self.by_name, name.to_owned(), || {
            match self.names.get(name)? {
                Some(profile) => self.fetch_by_id(profile.id),
                None => Ok(None),
            }
        })
    }

    fn fetch_by_id(&self, id: PlayerId) -> io::Result<Option<Arc<ResolvedProfile>>> {
        Self::cached(&self.by_id, id, || {
            let result = self.session.fetch_profile(id, true)?;
            if let (Some(profile), Some(sink)) = (&result, &self.on_fill) {
                sink(profile);
            }
            Ok(result.map(Arc::new))
        })
    }
}
