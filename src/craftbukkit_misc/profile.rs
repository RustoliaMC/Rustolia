use super::Uuid;
use std::collections::BTreeMap;

pub fn format_uuid(id: Uuid) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        id >> 96,
        (id >> 80) & 0xffff,
        (id >> 64) & 0xffff,
        (id >> 48) & 0xffff,
        id & 0xffff_ffff_ffff
    )
}

pub fn parse_uuid(value: &str) -> Option<Uuid> {
    if value.len() > 36 {
        return None;
    }
    let mut parts = value.split('-');
    let mut id = 0;
    for width in [32, 16, 16, 16, 48] {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        id = (id << width) | (u128::from_str_radix(part, 16).ok()? & ((1 << width) - 1));
    }
    parts.next().is_none().then_some(id)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

impl CraftProfileProperty {
    pub fn has_valid_signature(&self, verify: impl FnOnce(&str, &str) -> bool) -> bool {
        self.signature
            .as_deref()
            .is_some_and(|signature| verify(&self.value, signature))
    }

    pub fn encode_value(json: &str) -> String {
        let mut result = String::new();
        for chunk in json.as_bytes().chunks(3) {
            let a = chunk[0];
            let b = chunk.get(1).copied().unwrap_or(0);
            let c = chunk.get(2).copied().unwrap_or(0);
            result.push(BASE64[usize::from(a >> 2)] as char);
            result.push(BASE64[usize::from((a & 3) << 4 | b >> 4)] as char);
            result.push(if chunk.len() > 1 {
                BASE64[usize::from((b & 15) << 2 | c >> 6)] as char
            } else {
                '='
            });
            result.push(if chunk.len() > 2 {
                BASE64[usize::from(c & 63)] as char
            } else {
                '='
            });
        }
        result
    }

    pub fn decode_value(&self) -> Option<String> {
        let text = self.value.trim_end_matches('=');
        let pad = self.value.len() - text.len();
        if text.len() % 4 == 1 || pad > 2 || (pad != 0 && !self.value.len().is_multiple_of(4)) {
            return None;
        }
        let mut bytes = Vec::new();
        let mut accumulator = 0u16;
        let mut bits = 0;
        for byte in text.bytes() {
            let digit = BASE64.iter().position(|c| *c == byte)? as u16;
            accumulator = (accumulator << 6) | digit;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                bytes.push((accumulator >> bits) as u8);
            }
        }
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn serialize(&self) -> BTreeMap<String, String> {
        let mut map = BTreeMap::from([
            ("name".into(), self.name.clone()),
            ("value".into(), self.value.clone()),
        ]);
        if let Some(signature) = &self.signature {
            map.insert("signature".into(), signature.clone());
        }
        map
    }

    pub fn deserialize(map: &BTreeMap<String, String>) -> Option<Self> {
        Some(Self {
            name: map.get("name")?.clone(),
            value: map.get("value")?.clone(),
            signature: map.get("signature").cloned(),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkinModel {
    #[default]
    Classic,
    Slim,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextureData {
    pub skin: Option<String>,
    pub cape: Option<String>,
    pub model: SkinModel,
    pub timestamp: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftPlayerTextures {
    data: TextureData,
    property: Option<CraftProfileProperty>,
    dirty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidTextureUrl;

fn validate_texture(url: Option<&str>) -> Result<(), InvalidTextureUrl> {
    let Some(url) = url else {
        return Ok(());
    };
    let (_, remainder) = url.split_once("://").ok_or(InvalidTextureUrl)?;
    let (authority, path) = remainder.split_once('/').ok_or(InvalidTextureUrl)?;
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = authority.split(':').next().unwrap_or(authority);
    if host == "textures.minecraft.net"
        && path.starts_with("texture/")
        && !url.chars().any(char::is_whitespace)
    {
        Ok(())
    } else {
        Err(InvalidTextureUrl)
    }
}

impl CraftPlayerTextures {
    pub fn load(
        property: Option<&CraftProfileProperty>,
        parse: impl FnOnce(&str) -> Option<TextureData>,
    ) -> Self {
        let data = property
            .and_then(CraftProfileProperty::decode_value)
            .and_then(|json| parse(&json))
            .unwrap_or_default();
        Self {
            data,
            property: property.cloned(),
            dirty: false,
        }
    }
    pub fn data(&self) -> &TextureData {
        &self.data
    }
    pub fn is_empty(&self) -> bool {
        self.data.skin.is_none() && self.data.cape.is_none()
    }
    fn invalidate(&mut self) {
        self.dirty = true;
        self.data.timestamp = 0;
    }
    pub fn clear(&mut self) {
        self.data = TextureData::default();
        self.invalidate();
    }
    pub fn set_skin(
        &mut self,
        url: Option<String>,
        model: SkinModel,
    ) -> Result<(), InvalidTextureUrl> {
        validate_texture(url.as_deref())?;
        let model = if url.is_some() {
            model
        } else {
            SkinModel::Classic
        };
        if self.data.skin != url || self.data.model != model {
            self.data.skin = url;
            self.data.model = model;
            self.invalidate();
        }
        Ok(())
    }
    pub fn set_cape(&mut self, url: Option<String>) -> Result<(), InvalidTextureUrl> {
        validate_texture(url.as_deref())?;
        if self.data.cape != url {
            self.data.cape = url;
            self.invalidate();
        }
        Ok(())
    }
    pub fn is_signed(&self, verify: impl FnOnce(&str, &str) -> bool) -> bool {
        !self.dirty
            && self
                .property
                .as_ref()
                .is_some_and(|p| p.has_valid_signature(verify))
    }
    pub fn rebuild_property(
        &mut self,
        format: impl FnOnce(&TextureData) -> String,
    ) -> Option<&CraftProfileProperty> {
        if self.dirty {
            self.property = (!self.is_empty()).then(|| CraftProfileProperty {
                name: "textures".into(),
                value: CraftProfileProperty::encode_value(&format(&self.data)),
                signature: None,
            });
            self.dirty = false;
        }
        self.property.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileData {
    pub unique_id: Option<String>,
    pub name: Option<String>,
    pub properties: Vec<BTreeMap<String, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftPlayerProfile {
    pub id: Option<Uuid>,
    pub name: Option<String>,
    properties: BTreeMap<String, Vec<CraftProfileProperty>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidProfile;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvableProfile {
    Id(Uuid),
    Name(String),
    Resolved(CraftPlayerProfile),
}

impl CraftPlayerProfile {
    pub fn new(id: Option<Uuid>, name: Option<String>) -> Result<Self, InvalidProfile> {
        if id.is_none() && name.as_ref().is_none_or(|name| name.trim().is_empty()) {
            return Err(InvalidProfile);
        }
        if name
            .as_ref()
            .is_some_and(|name| name.len() > 16 || !name.bytes().all(|c| (33..127).contains(&c)))
        {
            return Err(InvalidProfile);
        }
        Ok(Self {
            id,
            name,
            properties: BTreeMap::new(),
        })
    }
    pub fn serialize(&self) -> ProfileData {
        ProfileData {
            unique_id: self.id.map(format_uuid),
            name: self.name.clone(),
            properties: self
                .properties()
                .map(CraftProfileProperty::serialize)
                .collect(),
        }
    }
    pub fn deserialize(data: ProfileData) -> Result<Self, InvalidProfile> {
        let id = data
            .unique_id
            .as_deref()
            .map(|id| parse_uuid(id).ok_or(InvalidProfile))
            .transpose()?;
        let mut profile = Self::new(id, data.name)?;
        for entry in data.properties {
            let property = CraftProfileProperty::deserialize(&entry).ok_or(InvalidProfile)?;
            profile
                .properties
                .entry(property.name.clone())
                .or_default()
                .push(property);
        }
        Ok(profile)
    }
    pub fn unique_id(&self) -> Option<Uuid> {
        self.id.filter(|id| *id != 0)
    }
    pub fn player_name(&self) -> Option<&str> {
        self.name.as_deref().filter(|name| !name.trim().is_empty())
    }
    pub fn property(&self, name: &str) -> Option<&CraftProfileProperty> {
        self.properties.get(name)?.first()
    }
    pub fn properties(&self) -> impl Iterator<Item = &CraftProfileProperty> {
        self.properties.values().flatten()
    }
    pub fn set_property(&mut self, name: &str, property: Option<CraftProfileProperty>) -> bool {
        match property {
            None => self.properties.remove(name).is_some(),
            Some(property) => {
                self.properties.insert(name.into(), vec![property]);
                true
            }
        }
    }
    pub fn from_game_profile(
        id: Uuid,
        name: String,
        properties: impl IntoIterator<Item = CraftProfileProperty>,
    ) -> Self {
        let mut profile = Self {
            id: Some(id),
            name: Some(name),
            properties: BTreeMap::new(),
        };
        for property in properties {
            profile
                .properties
                .entry(property.name.clone())
                .or_default()
                .push(property);
        }
        profile
    }
    pub fn resolvable(&self) -> ResolvableProfile {
        if self.properties.is_empty() {
            match (self.id, &self.name) {
                (Some(id), None) => return ResolvableProfile::Id(id),
                (None, Some(name)) => return ResolvableProfile::Name(name.clone()),
                _ => {}
            }
        }
        ResolvableProfile::Resolved(self.clone())
    }
    pub fn textures(&self, parse: impl FnOnce(&str) -> Option<TextureData>) -> CraftPlayerTextures {
        CraftPlayerTextures::load(self.property("textures"), parse)
    }
    pub fn complete(&self, textures: &CraftPlayerTextures) -> bool {
        self.unique_id().is_some() && self.player_name().is_some() && !textures.is_empty()
    }
    pub fn update(
        &self,
        by_name: impl FnOnce(&str) -> Option<Self>,
        by_id: impl FnOnce(Uuid) -> Option<Self>,
    ) -> Self {
        let profile = if self.unique_id().is_none() {
            self.player_name()
                .and_then(by_name)
                .unwrap_or_else(|| self.clone())
        } else {
            self.clone()
        };
        profile.unique_id().and_then(by_id).unwrap_or(profile)
    }
    pub fn set_textures(
        &mut self,
        textures: Option<&mut CraftPlayerTextures>,
        format: impl FnOnce(&TextureData) -> String,
    ) {
        let property = textures.and_then(|textures| textures.rebuild_property(format).cloned());
        self.set_property("textures", property);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_textures_discards_signed_payload_and_timestamp() {
        let property = CraftProfileProperty {
            name: "textures".into(),
            value: "e30=".into(),
            signature: Some("sig".into()),
        };
        let mut textures = CraftPlayerTextures::load(Some(&property), |json| {
            assert_eq!(json, "{}");
            Some(TextureData {
                timestamp: 5,
                ..Default::default()
            })
        });
        assert!(textures.is_signed(|_, signature| signature == "sig"));
        assert!(
            textures
                .set_cape(Some(
                    "https://textures.minecraft.net.example/texture/x".into()
                ))
                .is_err()
        );
        textures
            .set_cape(Some("https://textures.minecraft.net/texture/x".into()))
            .unwrap();
        assert!(!textures.is_signed(|_, _| true));
        assert_eq!(textures.data().timestamp, 0);
        assert_eq!(
            textures
                .rebuild_property(|_| "{}".into())
                .unwrap()
                .signature,
            None
        );
    }
}
