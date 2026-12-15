use super::{BlockPos, Error, Location, NamespacedKey, Uuid, Value};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryKind {
    Location,
    Long,
    Uuid,
    Boolean,
    Integer,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BukkitMemoryKey {
    pub key: NamespacedKey,
    pub kind: MemoryKind,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MinecraftMemoryKey(pub u32);

/// Host registries provide the runtime identity of a module and the exposed Bukkit key.
pub trait MemoryRegistry {
    fn minecraft_name(&self, module: MinecraftMemoryKey) -> Option<NamespacedKey>;
    fn minecraft_module(&self, key: &NamespacedKey) -> Option<MinecraftMemoryKey>;

    fn bukkit_key(&self, key: &NamespacedKey) -> Option<BukkitMemoryKey> {
        BUILTIN_MEMORY_KEYS
            .iter()
            .find(|(path, _)| key.as_str() == *path)
            .map(|(_, kind)| BukkitMemoryKey {
                key: key.clone(),
                kind: *kind,
            })
    }
}

pub struct CraftMemoryKey;

impl CraftMemoryKey {
    pub fn minecraft_to_bukkit(
        registry: &impl MemoryRegistry,
        module: Option<MinecraftMemoryKey>,
    ) -> Result<Option<BukkitMemoryKey>, Error> {
        let Some(module) = module else {
            return Ok(None);
        };
        let key = registry
            .minecraft_name(module)
            .ok_or(Error::InvalidArgument("unregistered memory module"))?;
        Ok(registry.bukkit_key(&key))
    }

    pub fn bukkit_to_minecraft(
        registry: &impl MemoryRegistry,
        key: Option<&BukkitMemoryKey>,
    ) -> Result<Option<MinecraftMemoryKey>, Error> {
        let Some(key) = key else { return Ok(None) };
        registry
            .minecraft_module(&key.key)
            .map(Some)
            .ok_or_else(|| Error::UnregisteredKey(key.key.clone()))
    }
}

pub trait MemoryWorlds {
    fn world_for_dimension(&self, dimension: &NamespacedKey) -> Option<NamespacedKey>;
    fn dimension_for_world(&self, world: &NamespacedKey) -> Option<NamespacedKey>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GlobalPos {
    pub dimension: NamespacedKey,
    pub position: BlockPos,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MinecraftMemoryValue {
    GlobalPos(GlobalPos),
    Long(i64),
    Uuid(Uuid),
    Boolean(bool),
    Integer(i32),
    Other(Value),
}

pub struct CraftMemoryMapper;

impl CraftMemoryMapper {
    pub fn from_nms(
        worlds: &impl MemoryWorlds,
        value: Option<MinecraftMemoryValue>,
    ) -> Result<Value, Error> {
        Ok(match value {
            Some(MinecraftMemoryValue::GlobalPos(pos)) => worlds
                .world_for_dimension(&pos.dimension)
                .map(|world| Value::Location(Location::at_block(world, pos.position)))
                .unwrap_or(Value::Null),
            Some(MinecraftMemoryValue::Long(value)) => Value::Long(value),
            Some(MinecraftMemoryValue::Uuid(value)) => Value::Uuid(value),
            Some(MinecraftMemoryValue::Boolean(value)) => Value::Bool(value),
            Some(MinecraftMemoryValue::Integer(value)) => Value::Int(value),
            _ => return Err(Error::Unsupported("Minecraft memory value")),
        })
    }

    pub fn to_nms(
        worlds: &impl MemoryWorlds,
        value: &Value,
    ) -> Result<Option<MinecraftMemoryValue>, Error> {
        Ok(Some(match value {
            Value::Null => return Ok(None),
            Value::Location(location) => MinecraftMemoryValue::GlobalPos(GlobalPos {
                dimension: location
                    .world
                    .as_ref()
                    .and_then(|world| worlds.dimension_for_world(world))
                    .ok_or(Error::UnknownWorld)?,
                position: location.block_position()?,
            }),
            Value::Long(value) => MinecraftMemoryValue::Long(*value),
            Value::Uuid(value) => MinecraftMemoryValue::Uuid(*value),
            Value::Bool(value) => MinecraftMemoryValue::Boolean(*value),
            Value::Int(value) => MinecraftMemoryValue::Integer(*value),
            _ => return Err(Error::Unsupported("Bukkit memory value")),
        }))
    }

    pub fn to_typed_nms(
        worlds: &impl MemoryWorlds,
        key: &BukkitMemoryKey,
        value: &Value,
    ) -> Result<Option<MinecraftMemoryValue>, Error> {
        let kind = match value {
            Value::Location(_) => MemoryKind::Location,
            Value::Long(_) => MemoryKind::Long,
            Value::Uuid(_) => MemoryKind::Uuid,
            Value::Bool(_) => MemoryKind::Boolean,
            Value::Int(_) => MemoryKind::Integer,
            Value::Null => return Ok(None),
            _ => return Err(Error::Unsupported("Bukkit memory value")),
        };
        if kind != key.kind {
            return Err(Error::InvalidArgument("memory key value kind"));
        }
        Self::to_nms(worlds, value)
    }
}

/// Memory keys declared by the pinned Bukkit API.
pub const BUILTIN_MEMORY_KEYS: &[(&str, MemoryKind)] = &[
    ("minecraft:admiring_disabled", MemoryKind::Boolean),
    ("minecraft:admiring_item", MemoryKind::Boolean),
    ("minecraft:angry_at", MemoryKind::Uuid),
    ("minecraft:ate_recently", MemoryKind::Boolean),
    ("minecraft:attack_cooling_down", MemoryKind::Boolean),
    ("minecraft:attack_target_cooldown", MemoryKind::Integer),
    ("minecraft:cant_reach_walk_target_since", MemoryKind::Long),
    ("minecraft:charge_cooldown_ticks", MemoryKind::Integer),
    ("minecraft:dancing", MemoryKind::Boolean),
    ("minecraft:danger_detected_recently", MemoryKind::Boolean),
    ("minecraft:disable_walk_to_admire_item", MemoryKind::Boolean),
    ("minecraft:gaze_cooldown_ticks", MemoryKind::Integer),
    ("minecraft:golem_detected_recently", MemoryKind::Boolean),
    ("minecraft:has_hunting_cooldown", MemoryKind::Boolean),
    ("minecraft:heard_bell_time", MemoryKind::Long),
    ("minecraft:hiding_place", MemoryKind::Location),
    ("minecraft:home", MemoryKind::Location),
    ("minecraft:hunted_recently", MemoryKind::Boolean),
    ("minecraft:is_panicking", MemoryKind::Boolean),
    ("minecraft:item_pickup_cooldown_ticks", MemoryKind::Integer),
    ("minecraft:job_site", MemoryKind::Location),
    ("minecraft:last_slept", MemoryKind::Long),
    ("minecraft:last_woken", MemoryKind::Long),
    ("minecraft:last_worked_at_poi", MemoryKind::Long),
    ("minecraft:liked_noteblock", MemoryKind::Location),
    (
        "minecraft:liked_noteblock_cooldown_ticks",
        MemoryKind::Integer,
    ),
    ("minecraft:liked_player", MemoryKind::Uuid),
    ("minecraft:long_jump_cooling_down", MemoryKind::Integer),
    ("minecraft:long_jump_mid_jump", MemoryKind::Boolean),
    ("minecraft:meeting_point", MemoryKind::Location),
    ("minecraft:pacified", MemoryKind::Boolean),
    ("minecraft:play_dead_ticks", MemoryKind::Integer),
    ("minecraft:potential_job_site", MemoryKind::Location),
    ("minecraft:ram_cooldown_ticks", MemoryKind::Integer),
    ("minecraft:sniffer_digging", MemoryKind::Boolean),
    ("minecraft:sniffer_happy", MemoryKind::Boolean),
    ("minecraft:spear_engage_time", MemoryKind::Integer),
    ("minecraft:spear_fleeing_time", MemoryKind::Integer),
    ("minecraft:temptation_cooldown_ticks", MemoryKind::Integer),
    (
        "minecraft:time_trying_to_reach_admire_item",
        MemoryKind::Integer,
    ),
    (
        "minecraft:transport_items_cooldown_ticks",
        MemoryKind::Integer,
    ),
    ("minecraft:universal_anger", MemoryKind::Boolean),
    ("minecraft:visible_adult_hoglin_count", MemoryKind::Integer),
    ("minecraft:visible_adult_piglin_count", MemoryKind::Integer),
    ("minecraft:sniffer_explored_positions", MemoryKind::Location),
];
