use crate::phys::{BlockPos, Vec3};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub struct DebugBeeInfo {
    pub hive_pos: Option<BlockPos>,
    pub flower_pos: Option<BlockPos>,
    pub travel_ticks: i32,
    pub blacklisted_hives: Vec<BlockPos>,
}

impl DebugBeeInfo {
    pub fn has_hive(&self, pos: BlockPos) -> bool {
        self.hive_pos == Some(pos)
    }
}

#[derive(Clone, Debug)]
pub struct DebugBrainDump {
    pub name: String,
    pub profession: String,
    pub xp: i32,
    pub health: f32,
    pub max_health: f32,
    pub inventory: String,
    pub wants_golem: bool,
    pub anger_level: i32,
    pub activities: Vec<String>,
    pub behaviors: Vec<String>,
    pub memories: Vec<String>,
    pub gossips: Vec<String>,
    pub pois: BTreeSet<BlockPos>,
    pub potential_pois: BTreeSet<BlockPos>,
}

pub struct BrainDumpSource {
    pub name: String,
    pub villager: Option<VillagerBrainDebug>,
    pub health: f32,
    pub max_health: f32,
    pub inventory: String,
    pub anger_level: Option<i32>,
    pub activities: Vec<String>,
    pub behaviors: Vec<String>,
    pub memories: Vec<BrainDebugMemory>,
}

pub struct VillagerBrainDebug {
    pub profession: String,
    pub xp: i32,
    pub wants_golem: bool,
    /// The resolved debug name, gossip type and weight of each entry.
    pub gossips: Vec<(String, String, i32)>,
}

pub struct BrainDebugMemory {
    pub key: String,
    pub value: Option<BrainDebugValue>,
    pub expiring: bool,
}

pub enum BrainDebugValue {
    Text(String),
    Entity([u8; 16]),
    Position(BlockPos),
    Collection(Vec<BrainDebugValue>),
    BellTime(i64),
}

impl BrainDebugValue {
    fn describe(
        &self,
        game_time: i64,
        entity_name: &impl Fn([u8; 16]) -> Option<String>,
    ) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Entity(id) => entity_name(*id).unwrap_or_else(|| "-".into()),
            Self::Position([x, y, z]) => format!("BlockPos{{x={x}, y={y}, z={z}}}"),
            Self::Collection(values) => {
                let parts: Vec<_> = values
                    .iter()
                    .map(|value| value.describe(game_time, entity_name))
                    .collect();
                format!("[{}]", parts.join(", "))
            }
            Self::BellTime(time) => format!("{} ticks ago", game_time.wrapping_sub(*time)),
        }
    }
}

impl DebugBrainDump {
    pub fn take_brain_dump(
        source: BrainDumpSource,
        game_time: i64,
        entity_name: impl Fn([u8; 16]) -> Option<String>,
    ) -> Self {
        let (profession, xp, wants_golem, gossips) = source.villager.map_or_else(
            || (String::new(), 0, false, Vec::new()),
            |villager| {
                (
                    villager.profession,
                    villager.xp,
                    villager.wants_golem,
                    villager
                        .gossips
                        .into_iter()
                        .map(|(name, kind, value)| format!("{name}: {kind}: {value}"))
                        .collect(),
                )
            },
        );
        let mut memories = Vec::with_capacity(source.memories.len());
        let mut pois = BTreeSet::new();
        let mut potential_pois = BTreeSet::new();
        for memory in source.memories {
            let key = memory
                .key
                .split_once(':')
                .map_or(memory.key.as_str(), |(_, path)| path);
            if let Some(BrainDebugValue::Position(pos)) = &memory.value {
                match key {
                    "job_site" | "home" | "meeting_point" => {
                        pois.insert(*pos);
                    }
                    "potential_job_site" => {
                        potential_pois.insert(*pos);
                    }
                    _ => {}
                }
            }
            let description = match memory.value {
                Some(value) => {
                    let description = value.describe(game_time, &entity_name);
                    if memory.expiring && !matches!(value, BrainDebugValue::BellTime(_)) {
                        format!("{description} (ttl: {game_time})")
                    } else {
                        description
                    }
                }
                None => "-".into(),
            };
            let mut text = format!("{key}: {description}");
            if text.encode_utf16().count() > 255 {
                let prefix: Vec<_> = text.encode_utf16().take(252).collect();
                text = String::from_utf16_lossy(&prefix) + "...";
            }
            memories.push(text);
        }
        memories.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        Self {
            name: source.name,
            profession,
            xp,
            health: source.health,
            max_health: source.max_health,
            inventory: source.inventory,
            wants_golem,
            anger_level: source.anger_level.unwrap_or(-1),
            activities: source.activities,
            behaviors: source.behaviors,
            memories,
            gossips,
            pois,
            potential_pois,
        }
    }

    pub fn has_poi(&self, pos: BlockPos) -> bool {
        self.pois.contains(&pos)
    }

    pub fn has_potential_poi(&self, pos: BlockPos) -> bool {
        self.potential_pois.contains(&pos)
    }
}

// Java record floats compare canonical NaNs and distinguish signed zero.
pub(super) fn float_equal(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

impl PartialEq for DebugBrainDump {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.profession == other.profession
            && self.xp == other.xp
            && float_equal(self.health, other.health)
            && float_equal(self.max_health, other.max_health)
            && self.inventory == other.inventory
            && self.wants_golem == other.wants_golem
            && self.anger_level == other.anger_level
            && self.activities == other.activities
            && self.behaviors == other.behaviors
            && self.memories == other.memories
            && self.gossips == other.gossips
            && self.pois == other.pois
            && self.potential_pois == other.potential_pois
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugBreezeInfo {
    pub attack_target: Option<i32>,
    pub jump_target: Option<BlockPos>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugEntityBlockIntersection {
    InBlock,
    InFluid,
    InAir,
}

impl DebugEntityBlockIntersection {
    pub fn from_id(id: i32) -> Self {
        match id {
            1 => Self::InFluid,
            2 => Self::InAir,
            _ => Self::InBlock,
        }
    }

    pub fn color(self) -> i32 {
        match self {
            Self::InBlock => 1_610_678_016,
            Self::InFluid => 1_610_612_991,
            Self::InAir => 1_613_968_179,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugGameEventInfo {
    pub event: u32,
    pub pos: Vec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugGameEventListenerInfo {
    pub listener_radius: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugGoalInfo {
    pub goals: Vec<DebugGoal>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugGoal {
    pub priority: i32,
    pub is_running: bool,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugHiveInfo {
    pub block_type: u32,
    pub occupant_count: i32,
    pub honey_level: i32,
    pub sedated: bool,
}

#[derive(Clone, Debug)]
pub struct DebugPathInfo {
    pub path: DebugPath,
    pub max_node_distance: f32,
}

impl PartialEq for DebugPathInfo {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && float_equal(self.max_node_distance, other.max_node_distance)
    }
}

#[derive(Clone, Debug)]
pub struct DebugPath {
    pub reached: bool,
    pub next_node_index: i32,
    pub target: BlockPos,
    pub nodes: Vec<DebugPathNode>,
    pub debug_data: Arc<DebugPathData>,
}

impl PartialEq for DebugPath {
    fn eq(&self, other: &Self) -> bool {
        self.next_node_index == other.next_node_index
            && Arc::ptr_eq(&self.debug_data, &other.debug_data)
            && self.reached == other.reached
            && self.target == other.target
            && self.nodes == other.nodes
    }
}

#[derive(Clone, Debug)]
pub struct DebugPathData {
    pub open_set: Vec<DebugPathNode>,
    pub closed_set: Vec<DebugPathNode>,
    pub target_nodes: Vec<DebugPathNode>,
}

#[derive(Clone, Debug)]
pub struct DebugPathNode {
    pub pos: BlockPos,
    pub walked_distance: f32,
    pub cost_malus: f32,
    pub closed: bool,
    pub path_type: u32,
    pub f: f32,
}

impl PartialEq for DebugPathNode {
    fn eq(&self, other: &Self) -> bool {
        self.pos == other.pos
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugPoiInfo {
    pub pos: BlockPos,
    pub poi_type: u32,
    pub free_ticket_count: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugStructureInfo {
    pub bounding_box: DebugBoundingBox,
    pub pieces: Vec<DebugStructurePiece>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugStructurePiece {
    pub bounding_box: DebugBoundingBox,
    pub is_start: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugBoundingBox {
    pub min: BlockPos,
    pub max: BlockPos,
}
