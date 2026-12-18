//! Paper profile data, cached completion, profile lookup and session hooks.

use std::collections::BTreeSet;

use super::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftPlayerProfile {
    id: Option<Uuid>,
    name: Option<String>,
    properties: Vec<ProfileProperty>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameProfile {
    pub id: Uuid,
    pub name: String,
    pub properties: Vec<ProfileProperty>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvableProfile {
    Id(Uuid),
    Name(String),
    Resolved(GameProfile),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileError {
    NameTooLong,
    InvalidName,
    TooManyProperties,
}

pub trait SharedPlayerProfile {
    fn id(&self) -> Option<Uuid>;
    fn name(&self) -> Option<&str>;
    fn property(&self, name: &str) -> Option<&ProfileProperty>;
    fn remove_property(&mut self, name: &str) -> bool;
    fn build_game_profile(&self) -> GameProfile;
    fn build_resolvable_profile(&self) -> ResolvableProfile;
}

fn validate_name(name: Option<&str>) -> Result<(), ProfileError> {
    if let Some(name) = name {
        if name.encode_utf16().count() > 16 {
            return Err(ProfileError::NameTooLong);
        }
        if !name.bytes().all(|c| (33..127).contains(&c)) {
            return Err(ProfileError::InvalidName);
        }
    }
    Ok(())
}

impl CraftPlayerProfile {
    pub const MAX_PROPERTIES: usize = 16;

    pub fn new(id: Option<Uuid>, name: Option<String>) -> Result<Self, ProfileError> {
        validate_name(name.as_deref())?;
        Ok(Self {
            id,
            name,
            properties: Vec::new(),
        })
    }
    pub fn from_game_profile(profile: GameProfile) -> Self {
        Self {
            id: Some(profile.id),
            name: Some(profile.name),
            properties: profile.properties,
        }
    }
    pub fn id(&self) -> Option<Uuid> {
        self.id
    }
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    pub fn properties(&self) -> &[ProfileProperty] {
        &self.properties
    }

    pub fn set_id(&mut self, id: Option<Uuid>) -> Option<Uuid> {
        std::mem::replace(&mut self.id, id)
    }
    pub fn set_name(&mut self, name: Option<String>) -> Result<Option<String>, ProfileError> {
        validate_name(name.as_deref())?;
        Ok(std::mem::replace(&mut self.name, name))
    }
    pub fn is_complete(&self) -> bool {
        self.id.is_some() && self.name().is_some_and(|name| !name.trim().is_empty())
    }
    pub fn has_textures(&self) -> bool {
        self.property("textures").is_some()
    }

    pub fn set_property(&mut self, property: ProfileProperty) -> Result<(), ProfileError> {
        if self
            .properties
            .iter()
            .filter(|previous| previous.name != property.name)
            .count()
            >= Self::MAX_PROPERTIES
        {
            return Err(ProfileError::TooManyProperties);
        }
        self.replace_property(property);
        Ok(())
    }

    fn replace_property(&mut self, property: ProfileProperty) {
        self.remove_property(&property.name);
        self.properties.push(property);
    }

    pub fn clear_properties(&mut self) {
        self.properties.clear();
    }

    fn merge_properties(&mut self, properties: impl IntoIterator<Item = ProfileProperty>) {
        for property in properties {
            self.replace_property(property);
        }
    }

    pub fn complete_from_cache(
        &mut self,
        cache: &mut impl ProfileCache,
        lookup_uuid: bool,
        online_mode: bool,
    ) -> bool {
        if self.id.is_none() {
            let name = self.name().unwrap_or_default();
            let profile = if online_mode {
                cache
                    .filled_by_name(name)
                    .or_else(|| lookup_uuid.then(|| cache.identity_by_name(name)).flatten())
            } else {
                Some(GameProfile {
                    id: offline_uuid(name),
                    name: name.into(),
                    properties: Vec::new(),
                })
            };
            if let Some(profile) = profile {
                let properties = std::mem::take(&mut self.properties);
                *self = Self::from_game_profile(profile);
                self.merge_properties(properties);
            }
        }

        if let Some(id) = self.id
            && (self.name().unwrap_or_default().is_empty() || !self.has_textures())
            && let Some(profile) = cache.filled_by_id(id).or_else(|| cache.identity_by_id(id))
        {
            if self.name().unwrap_or_default().is_empty() {
                let properties = std::mem::take(&mut self.properties);
                *self = Self::from_game_profile(profile);
                self.merge_properties(properties);
            } else {
                self.merge_properties(profile.properties);
            }
        }
        self.is_complete()
    }

    pub fn complete(
        &mut self,
        services: &mut impl ProfileServices,
        textures: bool,
        online_mode: bool,
    ) -> bool {
        if self.is_complete() && (!textures || self.has_textures()) {
            return true;
        }

        let cached = self.complete_from_cache(services, true, online_mode);
        if online_mode && (!cached || (textures && !self.has_textures())) {
            if let Some(result) = services.raw_fetch(self.id.unwrap_or_default(), true) {
                self.properties.clear();
                self.merge_properties(result.profile.properties);
            }
            if self.is_complete() {
                services.store_filled(self.build_game_profile());
            }
        }
        self.is_complete() && (!online_mode || !textures || self.has_textures())
    }

    pub fn updated(&self, services: &mut impl ProfileServices, online_mode: bool) -> Self {
        let mut profile = self.clone();
        profile.complete(services, true, online_mode);
        profile
    }
}

impl SharedPlayerProfile for CraftPlayerProfile {
    fn id(&self) -> Option<Uuid> {
        self.id
    }
    fn name(&self) -> Option<&str> {
        self.name()
    }
    fn property(&self, name: &str) -> Option<&ProfileProperty> {
        self.properties
            .iter()
            .find(|property| property.name == name)
    }
    fn remove_property(&mut self, name: &str) -> bool {
        let previous = self.properties.len();
        self.properties.retain(|property| property.name != name);
        self.properties.len() != previous
    }
    fn build_game_profile(&self) -> GameProfile {
        GameProfile {
            id: self.id.unwrap_or_default(),
            name: self.name.clone().unwrap_or_default(),
            properties: self.properties.clone(),
        }
    }
    fn build_resolvable_profile(&self) -> ResolvableProfile {
        match (self.id, &self.name, self.properties.is_empty()) {
            (Some(id), None, true) => ResolvableProfile::Id(id),
            (None, Some(name), true) => ResolvableProfile::Name(name.clone()),
            _ => ResolvableProfile::Resolved(self.build_game_profile()),
        }
    }
}

pub fn offline_uuid(name: &str) -> Uuid {
    let mut id = md5::compute(format!("OfflinePlayer:{name}")).0;
    id[6] = (id[6] & 0x0f) | 0x30;
    id[8] = (id[8] & 0x3f) | 0x80;
    id
}

pub trait ProfileCache {
    fn filled_by_name(&mut self, name: &str) -> Option<GameProfile>;
    fn filled_by_id(&mut self, id: Uuid) -> Option<GameProfile>;
    fn identity_by_name(&mut self, name: &str) -> Option<GameProfile>;
    fn identity_by_id(&mut self, id: Uuid) -> Option<GameProfile>;
    fn store_filled(&mut self, profile: GameProfile);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileResult {
    pub profile: GameProfile,
    pub actions: BTreeSet<String>,
}

pub trait ProfileServices: ProfileCache {
    fn raw_fetch(&mut self, id: Uuid, secure: bool) -> Option<ProfileResult>;
}

pub trait ProfileEvents {
    fn pre_lookup(&mut self, name: &str) -> Option<Uuid>;
    fn lookup(&mut self, profile: CraftPlayerProfile);
    fn pre_fill(&mut self, profile: &mut CraftPlayerProfile);
    fn fill(&mut self, profile: &mut CraftPlayerProfile);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameAndId {
    pub name: String,
    pub id: Uuid,
}

pub trait ProfileRepository {
    type Error;
    fn find(&mut self, name: &str) -> Result<Option<NameAndId>, Self::Error>;
    fn find_many(&mut self, names: &[&str]) -> Vec<Result<NameAndId, Self::Error>>;
}

pub struct PaperGameProfileRepository<R>(pub R);

impl<R: ProfileRepository> PaperGameProfileRepository<R> {
    pub fn find_profile_by_name(
        &mut self,
        name: &str,
        events: &mut impl ProfileEvents,
    ) -> Result<Option<NameAndId>, R::Error> {
        if let Some(id) = events.pre_lookup(name) {
            return Ok(Some(NameAndId {
                name: name.into(),
                id,
            }));
        }
        self.0.find(name)
    }

    pub fn find_profiles_by_names(
        &mut self,
        names: &[&str],
        events: &mut impl ProfileEvents,
        mut callback: impl FnMut(Result<NameAndId, R::Error>),
    ) {
        let mut missing = BTreeSet::new();
        for &name in names {
            if let Some(id) = events.pre_lookup(name) {
                callback(Ok(NameAndId {
                    name: name.into(),
                    id,
                }));
            } else {
                missing.insert(name);
            }
        }
        if missing.is_empty() {
            return;
        }
        for result in self.0.find_many(&missing.into_iter().collect::<Vec<_>>()) {
            if let Ok(profile) = &result {
                events.lookup(CraftPlayerProfile::from_game_profile(GameProfile {
                    id: profile.id,
                    name: profile.name.clone(),
                    properties: Vec::new(),
                }));
            }
            callback(result);
        }
    }
}

pub struct PaperMinecraftSessionService<S>(pub S);

impl<S: ProfileServices> PaperMinecraftSessionService<S> {
    pub fn fetch_profile(
        &mut self,
        input: GameProfile,
        secure: bool,
        events: &mut impl ProfileEvents,
    ) -> Option<ProfileResult> {
        let mut profile = CraftPlayerProfile::from_game_profile(input);
        events.pre_fill(&mut profile);
        if profile.has_textures() {
            return Some(ProfileResult {
                profile: profile.build_game_profile(),
                actions: BTreeSet::new(),
            });
        }
        let result = self.0.raw_fetch(profile.id().unwrap_or_default(), secure)?;
        let mut profile = CraftPlayerProfile::from_game_profile(result.profile);
        events.fill(&mut profile);
        Some(ProfileResult {
            profile: profile.build_game_profile(),
            actions: result.actions,
        })
    }

    pub fn fetch_by_id(&mut self, id: Uuid, secure: bool) -> Option<ProfileResult> {
        self.0.raw_fetch(id, secure)
    }
}

pub struct PaperServicesDiscoveryService<D> {
    pub discovery: D,
    pub services_key_set_enabled: bool,
}

impl<D> PaperServicesDiscoveryService<D> {
    pub fn create_session_service<S>(
        &self,
        factory: impl FnOnce(&D, bool) -> S,
    ) -> PaperMinecraftSessionService<S> {
        PaperMinecraftSessionService(factory(&self.discovery, self.services_key_set_enabled))
    }

    pub fn create_profile_repository<R>(
        &self,
        factory: impl FnOnce(&D) -> R,
    ) -> PaperGameProfileRepository<R> {
        PaperGameProfileRepository(factory(&self.discovery))
    }
}
