//! Legacy player profiles and the cache/session operations supplied by the server.

use std::collections::BTreeMap;

use super::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileError {
    InvalidName,
    NameTooLong,
    PropertyName,
    PropertyValue,
    Signature,
    TooManyProperties,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProfileProperty {
    name: String,
    value: String,
    signature: Option<String>,
}

impl ProfileProperty {
    pub fn new(
        name: impl Into<String>,
        value: impl Into<String>,
        signature: Option<String>,
    ) -> Result<Self, ProfileError> {
        let property = Self {
            name: name.into(),
            value: value.into(),
            signature,
        };
        if property.name.encode_utf16().count() > 64 {
            return Err(ProfileError::PropertyName);
        }
        if property.value.encode_utf16().count() > i16::MAX as usize {
            return Err(ProfileError::PropertyValue);
        }
        if property
            .signature
            .as_ref()
            .is_some_and(|s| s.encode_utf16().count() > 1024)
        {
            return Err(ProfileError::Signature);
        }
        Ok(property)
    }

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn value(&self) -> &str {
        &self.value
    }
    pub fn signature(&self) -> Option<&str> {
        self.signature.as_deref()
    }
    pub fn is_signed(&self) -> bool {
        self.signature.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerProfile {
    id: Option<Uuid>,
    name: Option<String>,
    properties: BTreeMap<String, ProfileProperty>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerHead<'a> {
    Id(Uuid),
    Name(&'a str),
    Profile(&'a PlayerProfile),
    Unspecified,
}

pub trait ProfileResolver {
    fn online_mode(&self) -> bool;
    fn offline_id(&self, name: &str) -> Uuid;
    fn filled_by_name(&self, name: &str) -> Option<PlayerProfile>;
    fn filled_by_id(&self, id: Uuid) -> Option<PlayerProfile>;
    fn identity_by_name(&mut self, name: &str) -> Option<PlayerProfile>;
    fn identity_by_id(&mut self, id: Uuid) -> Option<PlayerProfile>;
    fn fetch_signed(&mut self, id: Uuid) -> Option<PlayerProfile>;
    fn cache_filled(&mut self, profile: PlayerProfile);
}

impl PlayerProfile {
    pub const MAX_PROPERTIES: usize = 16;

    pub fn new(id: Option<Uuid>, name: Option<String>) -> Result<Self, ProfileError> {
        validate_name(name.as_deref())?;
        Ok(Self {
            id,
            name,
            properties: BTreeMap::new(),
        })
    }

    pub fn id(&self) -> Option<Uuid> {
        self.id
    }
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    pub fn set_id(&mut self, id: Option<Uuid>) -> Option<Uuid> {
        std::mem::replace(&mut self.id, id)
    }
    pub fn set_name(&mut self, name: Option<String>) -> Result<Option<String>, ProfileError> {
        validate_name(name.as_deref())?;
        Ok(std::mem::replace(&mut self.name, name))
    }
    pub fn properties(&self) -> impl ExactSizeIterator<Item = &ProfileProperty> {
        self.properties.values()
    }
    pub fn property(&self, name: &str) -> Option<&ProfileProperty> {
        self.properties.get(name)
    }
    pub fn has_property(&self, name: &str) -> bool {
        self.properties.contains_key(name)
    }
    pub fn textures(&self) -> Option<&ProfileProperty> {
        self.property("textures")
    }
    pub fn has_textures(&self) -> bool {
        self.has_property("textures")
    }
    pub fn set_textures(&mut self, property: Option<ProfileProperty>) -> Result<(), ProfileError> {
        if let Some(mut property) = property {
            property.name = "textures".to_owned();
            self.set_property(property)
        } else {
            self.remove_property("textures");
            Ok(())
        }
    }
    pub fn set_property(&mut self, property: ProfileProperty) -> Result<(), ProfileError> {
        if self.properties.len() >= Self::MAX_PROPERTIES && !self.has_property(property.name()) {
            return Err(ProfileError::TooManyProperties);
        }
        self.properties.insert(property.name.clone(), property);
        Ok(())
    }
    pub fn set_properties(
        &mut self,
        properties: impl IntoIterator<Item = ProfileProperty>,
    ) -> Result<(), ProfileError> {
        let mut updated = self.clone();
        for property in properties {
            updated.set_property(property)?;
        }
        self.properties = updated.properties;
        Ok(())
    }
    pub fn remove_property(&mut self, name: &str) -> bool {
        self.properties.remove(name).is_some()
    }
    pub fn remove_properties<'a>(
        &mut self,
        properties: impl IntoIterator<Item = &'a ProfileProperty>,
    ) -> bool {
        let mut removed = false;
        for property in properties {
            removed |= self.remove_property(property.name());
        }
        removed
    }
    pub fn clear_properties(&mut self) {
        self.properties.clear();
    }
    pub fn is_complete(&self) -> bool {
        self.id.is_some() && self.name().is_some_and(|name| !name.trim().is_empty())
    }

    pub fn player_head(&self) -> PlayerHead<'_> {
        if !self.properties.is_empty() {
            PlayerHead::Profile(self)
        } else if let Some(id) = self.id {
            PlayerHead::Id(id)
        } else if let Some(name) = self.name() {
            PlayerHead::Name(name)
        } else {
            PlayerHead::Unspecified
        }
    }

    pub fn complete_from_cache(
        &mut self,
        resolver: &mut impl ProfileResolver,
    ) -> Result<bool, ProfileError> {
        self.complete_from_cache_with(false, resolver.online_mode(), resolver)
    }

    pub fn complete_from_cache_with(
        &mut self,
        lookup_uuid: bool,
        online_mode: bool,
        resolver: &mut impl ProfileResolver,
    ) -> Result<bool, ProfileError> {
        let original_name_empty = self.name().unwrap_or_default().is_empty();
        let mut updated = self.clone();
        if updated.id.is_none() {
            let name = updated.name().unwrap_or_default();
            let cached = if online_mode {
                resolver.filled_by_name(name).or_else(|| {
                    lookup_uuid
                        .then(|| resolver.identity_by_name(name))
                        .flatten()
                })
            } else {
                Some(Self::new(
                    Some(resolver.offline_id(name)),
                    Some(name.to_owned()),
                )?)
            };
            if let Some(mut cached) = cached {
                cached.set_properties(updated.properties.into_values())?;
                updated = cached;
            }
        }

        if let Some(id) = updated.id
            && (original_name_empty || !updated.has_textures())
            && let Some(mut cached) = resolver
                .filled_by_id(id)
                .or_else(|| resolver.identity_by_id(id))
        {
            if updated.name().unwrap_or_default().is_empty() {
                cached.set_properties(updated.properties.into_values())?;
                updated = cached;
            } else {
                updated.set_properties(cached.properties.into_values())?;
            }
        }
        *self = updated;
        Ok(self.is_complete())
    }

    pub fn complete(
        &mut self,
        textures: bool,
        resolver: &mut impl ProfileResolver,
    ) -> Result<bool, ProfileError> {
        self.complete_with(textures, resolver.online_mode(), resolver)
    }

    pub fn complete_with(
        &mut self,
        textures: bool,
        online_mode: bool,
        resolver: &mut impl ProfileResolver,
    ) -> Result<bool, ProfileError> {
        if self.is_complete() && (!textures || self.has_textures()) {
            return Ok(true);
        }
        let cached = self.complete_from_cache_with(true, online_mode, resolver)?;
        if online_mode && (!cached || (textures && !self.has_textures())) {
            if let Some(fetched) = resolver.fetch_signed(self.id.unwrap_or([0; 16])) {
                self.properties = fetched.properties;
            }
            if self.is_complete() {
                resolver.cache_filled(self.clone());
            }
        }
        Ok(self.is_complete() && (!online_mode || !textures || self.has_textures()))
    }

    /// The host may schedule this operation on its blocking profile executor.
    pub fn update(&self, resolver: &mut impl ProfileResolver) -> Result<Self, ProfileError> {
        let mut updated = self.clone();
        updated.complete(true, resolver)?;
        Ok(updated)
    }
}

fn validate_name(name: Option<&str>) -> Result<(), ProfileError> {
    if let Some(name) = name {
        if name.encode_utf16().count() > 16 {
            return Err(ProfileError::NameTooLong);
        }
        if !name.bytes().all(|character| (33..127).contains(&character)) {
            return Err(ProfileError::InvalidName);
        }
    }
    Ok(())
}
