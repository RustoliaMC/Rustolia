//! Detached plugin services. Mutable values belong to the plugin session or
//! callback that supplies them. The world continues to own its live data.

use rustolia::{
    bukkit_api_misc::{
        map::{MapPalette, Rgba},
        permissions::{PermissibleBase, PermissionRegistry},
    },
    bukkit_api_systems::{conversations::Conversation, scoreboard::Criteria},
    craftbukkit_core::scoreboard::CraftCriteria,
    craftbukkit_misc::{
        map::CraftMapCanvas,
        persistence::{CraftPersistentDataContainer, NbtError, PersistentDataType, TypeMismatch},
        profile::{CraftPlayerProfile, InvalidProfile, format_uuid},
    },
    paper_api_legacy::profile::{PlayerProfile, ProfileError},
    paper_api_surfaces::{Key, persistence as paper},
};

#[derive(Clone, Copy)]
pub(crate) struct HostConfig {
    cache_entity_types: bool,
    pub(crate) tile_entity_snapshot_creation: bool,
}

impl From<&rustolia::config::ServerConfig> for HostConfig {
    fn from(config: &rustolia::config::ServerConfig) -> Self {
        Self {
            cache_entity_types: config.cache_minecraft2_bukkit_entity_type_conversion,
            tile_entity_snapshot_creation: config.tile_entity_snapshot_creation,
        }
    }
}

pub fn config_flags() -> Option<i32> {
    let flags = crate::plugins::live_access()?.host_config;
    Some(
        i32::from(flags.cache_entity_types) | (i32::from(flags.tile_entity_snapshot_creation) << 1),
    )
}

pub fn permission(
    principal: &PermissibleBase,
    registry: &dyn PermissionRegistry,
    node: &str,
) -> bool {
    principal.has_permission(registry, node)
}

pub fn scoreboard_tags(player: super::entities::PlayerHandle) -> Option<Vec<String>> {
    crate::plugins::bridge_access(player.session)?
        .players
        .scoreboard_tags(player.id)
}

pub fn change_scoreboard_tag(
    player: super::entities::PlayerHandle,
    name: &str,
    add: bool,
) -> Option<bool> {
    crate::plugins::bridge_access(player.session)?
        .players
        .change_scoreboard_tag(player.id, name, add)
}

pub fn scoreboard_criteria(criteria: &Criteria) -> CraftCriteria {
    CraftCriteria::from_bukkit(criteria.name())
}

pub fn conversation_input(conversation: &mut Conversation, input: &str, now: std::time::Duration) {
    conversation.accept_input(input, now);
}

pub fn render_map_pixel(canvas: &mut CraftMapCanvas, x: i32, y: i32, color: Rgba) -> bool {
    canvas.set_pixel(x, y, MapPalette::match_color(&color) as u8)
}

pub struct Profiles {
    pub craft: CraftPlayerProfile,
    pub paper: PlayerProfile,
    pub bukkit: rustolia::bukkit_api_misc::profile::PlayerProfile,
}

#[derive(Debug)]
pub enum ProfileProjectionError {
    Craft(InvalidProfile),
    Legacy(ProfileError),
}

pub fn profile(id: Option<u128>, name: Option<String>) -> Result<Profiles, ProfileProjectionError> {
    Ok(Profiles {
        craft: CraftPlayerProfile::new(id, name.clone()).map_err(ProfileProjectionError::Craft)?,
        paper: PlayerProfile::new(id.map(u128::to_be_bytes), name.clone())
            .map_err(ProfileProjectionError::Legacy)?,
        bukkit: rustolia::bukkit_api_misc::profile::PlayerProfile::new(id.map(format_uuid), name),
    })
}

#[derive(Default)]
pub struct PersistentData(CraftPersistentDataContainer);

impl PersistentData {
    pub fn set<T: PersistentDataType>(&mut self, key: &rustolia::craftbukkit_misc::Key, value: T) {
        self.0.set(key, value);
    }

    pub fn get<T: PersistentDataType>(
        &self,
        key: &rustolia::craftbukkit_misc::Key,
    ) -> Result<Option<T>, TypeMismatch> {
        self.0.get(key)
    }

    pub fn serialize(&self) -> Result<Vec<u8>, NbtError> {
        self.0.serialize_to_bytes()
    }

    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), NbtError> {
        self.0.read_from_bytes(bytes, true)
    }

    /// Supply an owned Paper snapshot before calling plugin code.
    pub fn paper_snapshot(&self) -> Option<paper::Compound> {
        paper_compound(self.0.compound())
    }

    pub fn contains(&self, key: &Key) -> bool {
        key.to_string()
            .parse()
            .is_ok_and(|key| self.0.raw_tag(&key).is_some())
    }
}

fn paper_compound(
    data: &rustolia::craftbukkit_misc::persistence::Compound,
) -> Option<paper::Compound> {
    if data.raw_entries().next().is_some() {
        return None;
    }
    data.iter()
        .map(|(name, tag)| Some((name.clone(), paper_tag(tag)?)))
        .collect()
}

fn paper_tag(tag: &rustolia::craftbukkit_misc::persistence::Tag) -> Option<paper::Tag> {
    use rustolia::craftbukkit_misc::persistence::Tag;
    Some(match tag {
        Tag::Byte(value) => paper::Tag::Byte(*value),
        Tag::Short(value) => paper::Tag::Short(*value),
        Tag::Int(value) => paper::Tag::Int(*value),
        Tag::Long(value) => paper::Tag::Long(*value),
        Tag::Float(bits) => paper::Tag::Float(f32::from_bits(*bits)),
        Tag::Double(bits) => paper::Tag::Double(f64::from_bits(*bits)),
        Tag::ByteArray(values) => paper::Tag::ByteArray(values.clone()),
        Tag::String(value) => paper::Tag::String(value.as_str()?.to_owned()),
        Tag::List(values) => paper::Tag::List(values.iter().map(paper_tag).collect::<Option<_>>()?),
        Tag::Compound(value) => paper::Tag::Compound(paper_compound(value)?),
        Tag::IntArray(values) => paper::Tag::IntArray(values.clone()),
        Tag::LongArray(values) => paper::Tag::LongArray(values.clone()),
    })
}
