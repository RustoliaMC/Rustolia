pub use super::profile_texture::PropertyTextureDecoder;
use std::collections::{BTreeMap, HashMap};

pub type ProfileId = [u8; 16];
pub const MAX_PROPERTIES: usize = 16;
pub const TEXTURES: &str = "textures";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Name,
    PropertyLimit,
    PropertyLength,
    TextureUrl,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

impl ProfileProperty {
    pub fn validate_for_codec(&self) -> Result<(), Error> {
        if self.name.encode_utf16().count() > 64
            || self.value.encode_utf16().count() > 32_767
            || self
                .signature
                .as_ref()
                .is_some_and(|value| value.encode_utf16().count() > 1024)
        {
            return Err(Error::PropertyLength);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MutablePropertyMap(BTreeMap<String, Vec<ProfileProperty>>);

impl MutablePropertyMap {
    pub fn values(&self) -> impl Iterator<Item = &ProfileProperty> {
        self.0.values().flatten()
    }

    pub fn get(&self, name: &str) -> &[ProfileProperty] {
        self.0.get(name).map(Vec::as_slice).unwrap_or_default()
    }

    pub fn insert(&mut self, property: ProfileProperty) -> bool {
        let values = self.0.entry(property.name.clone()).or_default();
        if values.contains(&property) {
            return false;
        }
        values.push(property);
        true
    }

    pub fn remove(&mut self, name: &str) -> bool {
        self.0.remove(name).is_some()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperPlayerProfile {
    id: Option<ProfileId>,
    name: Option<String>,
    properties: MutablePropertyMap,
}

impl PaperPlayerProfile {
    pub fn new(id: Option<ProfileId>, name: Option<String>) -> Result<Self, Error> {
        Self::validate_name(name.as_deref())?;
        Ok(Self {
            id,
            name,
            properties: MutablePropertyMap::default(),
        })
    }

    fn validate_name(name: Option<&str>) -> Result<(), Error> {
        if name.is_some_and(|name| name.len() > 16 || !name.bytes().all(|c| (33..127).contains(&c)))
        {
            return Err(Error::Name);
        }
        Ok(())
    }

    pub fn id(&self) -> Option<ProfileId> {
        self.id
    }
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    pub fn set_id(&mut self, id: Option<ProfileId>) -> Option<ProfileId> {
        std::mem::replace(&mut self.id, id)
    }
    pub fn set_name(&mut self, name: Option<String>) -> Result<Option<String>, Error> {
        Self::validate_name(name.as_deref())?;
        Ok(std::mem::replace(&mut self.name, name))
    }
    pub fn is_complete(&self) -> bool {
        self.id.is_some() && self.name.as_ref().is_some_and(|name| !name.is_empty())
    }
    pub fn properties(&self) -> &MutablePropertyMap {
        &self.properties
    }
    pub fn property(&self, name: &str) -> Option<&ProfileProperty> {
        self.properties.get(name).first()
    }
    pub fn has_textures(&self) -> bool {
        self.property(TEXTURES).is_some()
    }
    pub fn remove_property(&mut self, name: &str) -> bool {
        self.properties.remove(name)
    }
    pub fn clear_properties(&mut self) {
        self.properties.clear();
    }

    pub fn set_property(&mut self, property: ProfileProperty) -> Result<(), Error> {
        if self.properties.values().count() - self.properties.get(&property.name).len()
            >= MAX_PROPERTIES
        {
            return Err(Error::PropertyLimit);
        }
        self.properties.remove(&property.name);
        self.properties.insert(property);
        Ok(())
    }

    pub fn textures(&self, decoder: &impl TextureDecoder) -> Textures {
        self.property(TEXTURES)
            .and_then(|property| decoder.decode(property))
            .unwrap_or_default()
    }

    pub fn textures_signed(&self, decoder: &impl TextureDecoder) -> bool {
        self.property(TEXTURES).is_some_and(|property| {
            property.signature.is_some() && decoder.verify_signature(property)
        })
    }

    pub fn set_skin(
        &mut self,
        decoder: &impl TextureDecoder,
        skin: Option<&str>,
        model: SkinModel,
    ) -> Result<(), Error> {
        if let Some(url) = skin {
            validate_texture_url(url)?;
        }
        let mut textures = self.textures(decoder);
        let model = if skin.is_none() {
            SkinModel::Classic
        } else {
            model
        };
        if textures.skin.as_deref() == skin && textures.model == model {
            return Ok(());
        }
        textures.skin = skin.map(str::to_owned);
        textures.model = model;
        self.set_unsigned_textures(&textures)
    }

    pub fn set_cape(
        &mut self,
        decoder: &impl TextureDecoder,
        cape: Option<&str>,
    ) -> Result<(), Error> {
        if let Some(url) = cape {
            validate_texture_url(url)?;
        }
        let mut textures = self.textures(decoder);
        if textures.cape.as_deref() == cape {
            return Ok(());
        }
        textures.cape = cape.map(str::to_owned);
        self.set_unsigned_textures(&textures)
    }

    pub fn copy_textures_from(
        &mut self,
        source: Option<&Self>,
        decoder: &impl TextureDecoder,
    ) -> Result<(), Error> {
        let Some(source) = source else {
            self.remove_property(TEXTURES);
            return Ok(());
        };
        let Some(property) = source.property(TEXTURES) else {
            self.remove_property(TEXTURES);
            return Ok(());
        };
        if (self.id, &self.name) == (source.id, &source.name) {
            self.set_property(property.clone())
        } else {
            self.set_unsigned_textures(&source.textures(decoder))
        }
    }

    fn set_unsigned_textures(&mut self, textures: &Textures) -> Result<(), Error> {
        let mut entries = Vec::new();
        if let Some(skin) = &textures.skin {
            let metadata = if textures.model == SkinModel::Slim {
                r#","metadata":{"model":"slim"}"#
            } else {
                ""
            };
            entries.push(format!(
                r#""SKIN":{{"url":{}{metadata}}}"#,
                json_string(skin)
            ));
        }
        if let Some(cape) = &textures.cape {
            entries.push(format!(r#""CAPE":{{"url":{}}}"#, json_string(cape)));
        }
        if entries.is_empty() {
            self.remove_property(TEXTURES);
            return Ok(());
        }
        let json = format!(r#"{{"textures":{{{}}}}}"#, entries.join(","));
        self.set_property(ProfileProperty {
            name: TEXTURES.into(),
            value: base64(json.as_bytes()),
            signature: None,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SkinModel {
    #[default]
    Classic,
    Slim,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Textures {
    pub skin: Option<String>,
    pub model: SkinModel,
    pub cape: Option<String>,
    pub timestamp: i64,
}

/// Adapts the server's profile-property JSON decoder and session-service public keys.
pub trait TextureDecoder {
    fn decode(&self, property: &ProfileProperty) -> Option<Textures>;
    fn verify_signature(&self, property: &ProfileProperty) -> bool;
}

pub fn validate_texture_url(url: &str) -> Result<(), Error> {
    let (scheme, rest) = url.split_once("://").ok_or(Error::TextureUrl)?;
    let (authority, path) = rest.split_once('/').ok_or(Error::TextureUrl)?;
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host_port.split_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host,
        Some(_) => return Err(Error::TextureUrl),
        None => host_port,
    };
    if scheme.is_empty()
        || !scheme.as_bytes()[0].is_ascii_alphabetic()
        || !scheme
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'.' | b'-'))
        || host != "textures.minecraft.net"
        || !path.starts_with("texture/")
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(Error::TextureUrl);
    }
    Ok(())
}

fn json_string(value: &str) -> String {
    let mut result = String::from("\"");
    for c in value.chars() {
        match c {
            '"' | '\\' => {
                result.push('\\');
                result.push(c);
            }
            c @ ('<' | '>' | '&' | '=' | '\'' | '\u{2028}' | '\u{2029}') => {
                result.push_str(&format!("\\u{:04x}", u32::from(c)))
            }
            c if c.is_control() => result.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => result.push(c),
        }
    }
    result.push('"');
    result
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        for (index, code) in [
            a >> 2,
            (a & 3) << 4 | b >> 4,
            (b & 15) << 2 | c >> 6,
            c & 63,
        ]
        .into_iter()
        .enumerate()
        {
            output.push(if index > chunk.len() {
                '='
            } else {
                char::from(ALPHABET[usize::from(code)])
            });
        }
    }
    output
}

#[derive(Default)]
pub struct PaperFilledProfileCache {
    names: HashMap<String, ProfileId>,
    profiles: HashMap<ProfileId, (PaperPlayerProfile, u128)>,
    operation: u128,
}

impl PaperFilledProfileCache {
    pub fn add(&mut self, profile: PaperPlayerProfile) -> bool {
        let (Some(id), Some(name)) = (profile.id(), profile.name()) else {
            return false;
        };
        self.names.insert(name.into(), id);
        if let Some((old, _)) = self.profiles.insert(id, (profile, self.operation))
            && let Some(old_name) = old.name()
            && self.profiles[&id].0.name() != Some(old_name)
            && self.names.get(old_name) == Some(&id)
        {
            self.names.remove(old_name);
        }
        self.operation += 1;
        true
    }

    pub fn by_id(&mut self, id: ProfileId) -> Option<&PaperPlayerProfile> {
        let (profile, last) = self.profiles.get_mut(&id)?;
        *last = self.operation;
        self.operation += 1;
        Some(profile)
    }

    pub fn by_name(&mut self, name: &str) -> Option<&PaperPlayerProfile> {
        let id = *self.names.get(name)?;
        self.by_id(id)
    }

    pub fn update_if_cached(&mut self, profile: PaperPlayerProfile) -> bool {
        profile
            .id()
            .is_some_and(|id| self.profiles.contains_key(&id))
            && self.add(profile)
    }

    /// Call on the server's 15-second cleanup cadence.
    pub fn cleanup(&mut self, capacity: usize) {
        let remove = self.profiles.len().saturating_sub(capacity);
        if remove == 0 {
            return;
        }
        let mut ages: Vec<_> = self
            .profiles
            .iter()
            .map(|(&id, (_, age))| (*age, id))
            .collect();
        ages.sort_unstable();
        for (_, id) in ages.into_iter().take(remove) {
            if let Some((profile, _)) = self.profiles.remove(&id)
                && let Some(name) = profile.name()
                && self.names.get(name) == Some(&id)
            {
                self.names.remove(name);
            }
        }
    }
}

/// Session-service and name-resolution operations supplied by the server.
pub trait ProfileLookup {
    fn filled_by_name(&mut self, name: &str) -> Option<PaperPlayerProfile>;
    fn filled_by_id(&mut self, id: ProfileId) -> Option<PaperPlayerProfile>;
    fn identity_by_name(&mut self, name: &str) -> Option<PaperPlayerProfile>;
    fn identity_by_id(&mut self, id: ProfileId) -> Option<PaperPlayerProfile>;
    fn offline_id(&mut self, name: &str) -> ProfileId;
    fn fetch_signed(&mut self, id: ProfileId) -> Option<PaperPlayerProfile>;
    fn store_filled(&mut self, profile: PaperPlayerProfile);
}

impl PaperPlayerProfile {
    fn overlay(target: &mut MutablePropertyMap, source: &MutablePropertyMap) {
        for property in source.values() {
            target.remove(&property.name);
            target.insert(property.clone());
        }
    }

    pub fn complete_from_cache(
        &mut self,
        service: &mut impl ProfileLookup,
        lookup_id: bool,
        online: bool,
    ) -> bool {
        if self.id.is_none() {
            let name = self.name().unwrap_or_default();
            let cached = if online {
                service.filled_by_name(name).or_else(|| {
                    if lookup_id {
                        service.identity_by_name(name)
                    } else {
                        None
                    }
                })
            } else {
                Self::new(Some(service.offline_id(name)), Some(name.to_owned())).ok()
            };
            if let Some(mut cached) = cached {
                Self::overlay(&mut cached.properties, &self.properties);
                self.id = cached.id;
                self.name = cached.name;
                self.properties = cached.properties;
            }
        }

        if let Some(id) = self.id
            && (self.name().unwrap_or_default().is_empty() || !self.has_textures())
            && let Some(mut cached) = service
                .filled_by_id(id)
                .or_else(|| service.identity_by_id(id))
        {
            if self.name().unwrap_or_default().is_empty() {
                Self::overlay(&mut cached.properties, &self.properties);
                self.name = cached.name;
                self.properties = cached.properties;
            } else {
                Self::overlay(&mut self.properties, &cached.properties);
            }
        }
        self.is_complete()
    }

    pub fn complete(
        &mut self,
        service: &mut impl ProfileLookup,
        textures: bool,
        online: bool,
    ) -> bool {
        if self.is_complete() && (!textures || self.has_textures()) {
            return true;
        }
        let cached = self.complete_from_cache(service, true, online);
        if online && (!cached || (textures && !self.has_textures())) {
            if let Some(filled) = self.id.and_then(|id| service.fetch_signed(id)) {
                self.clear_properties();
                Self::overlay(&mut self.properties, &filled.properties);
            }
            if self.is_complete() {
                service.store_filled(self.clone());
            }
        }
        self.is_complete() && (!online || !textures || self.has_textures())
    }
}
