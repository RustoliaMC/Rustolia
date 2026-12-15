use super::{
    DebugBeeInfo, DebugBrainDump, DebugBreezeInfo, DebugEntityBlockIntersection,
    DebugGameEventInfo, DebugGameEventListenerInfo, DebugGoalInfo, DebugHiveInfo, DebugPathInfo,
    DebugPoiInfo, DebugStructureInfo,
};
use crate::phys::BlockPos;
use std::{
    collections::{BTreeSet, HashMap},
    fmt,
    sync::RwLock,
};

pub type PlayerId = [u8; 16];
pub use crate::region::ChunkPos;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum DebugSubscription {
    DedicatedServerTickTime,
    Bees,
    Brains,
    Breezes,
    GoalSelectors,
    EntityPaths,
    EntityBlockIntersections,
    BeeHives,
    Pois,
    RedstoneWireOrientations,
    VillageSections,
    Raids,
    Structures,
    GameEventListeners,
    NeighborUpdates,
    GameEvents,
}

pub struct DebugSubscriptions;

impl DebugSubscriptions {
    pub const ALL: [DebugSubscription; 16] = {
        use DebugSubscription::*;
        [
            DedicatedServerTickTime,
            Bees,
            Brains,
            Breezes,
            GoalSelectors,
            EntityPaths,
            EntityBlockIntersections,
            BeeHives,
            Pois,
            RedstoneWireOrientations,
            VillageSections,
            Raids,
            Structures,
            GameEventListeners,
            NeighborUpdates,
            GameEvents,
        ]
    };

    pub fn by_id(id: u32) -> Option<DebugSubscription> {
        Self::ALL.get(id as usize).copied()
    }

    pub fn by_name(name: &str) -> Option<DebugSubscription> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        Self::ALL.into_iter().find(|entry| entry.name() == name)
    }

    pub const fn bootstrap() -> DebugSubscription {
        DebugSubscription::DedicatedServerTickTime
    }
}

impl DebugSubscription {
    pub const DOES_NOT_EXPIRE: u32 = 0;

    pub const fn id(self) -> u32 {
        self as u32
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::DedicatedServerTickTime => "dedicated_server_tick_time",
            Self::Bees => "bees",
            Self::Brains => "brains",
            Self::Breezes => "breezes",
            Self::GoalSelectors => "goal_selectors",
            Self::EntityPaths => "entity_paths",
            Self::EntityBlockIntersections => "entity_block_intersections",
            Self::BeeHives => "bee_hives",
            Self::Pois => "pois",
            Self::RedstoneWireOrientations => "redstone_wire_orientations",
            Self::VillageSections => "village_sections",
            Self::Raids => "raids",
            Self::Structures => "structures",
            Self::GameEventListeners => "game_event_listeners",
            Self::NeighborUpdates => "neighbor_updates",
            Self::GameEvents => "game_events",
        }
    }

    pub const fn has_value_codec(self) -> bool {
        !matches!(self, Self::DedicatedServerTickTime)
    }

    pub const fn expire_after_ticks(self) -> u32 {
        match self {
            Self::EntityBlockIntersections => 100,
            Self::RedstoneWireOrientations | Self::NeighborUpdates => 200,
            Self::GameEvents => 60,
            _ => Self::DOES_NOT_EXPIRE,
        }
    }

    pub fn pack_update(self, value: Option<DebugValue>) -> DebugUpdate {
        assert!(self.has_value_codec());
        assert!(
            value
                .as_ref()
                .is_none_or(|value| value.subscription() == self)
        );
        DebugUpdate {
            subscription: self,
            value,
        }
    }

    pub fn empty_update(self) -> DebugUpdate {
        self.pack_update(None)
    }

    pub fn pack_event(self, value: DebugValue) -> DebugEvent {
        assert_eq!(value.subscription(), self);
        DebugEvent { value }
    }
}

impl fmt::Display for DebugSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "minecraft:{}", self.name())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DebugValue {
    Bees(DebugBeeInfo),
    Brains(Box<DebugBrainDump>),
    Breezes(DebugBreezeInfo),
    GoalSelectors(DebugGoalInfo),
    EntityPaths(DebugPathInfo),
    EntityBlockIntersections(DebugEntityBlockIntersection),
    BeeHives(DebugHiveInfo),
    Pois(DebugPoiInfo),
    RedstoneWireOrientations(u8),
    VillageSections,
    Raids(Vec<BlockPos>),
    Structures(Vec<DebugStructureInfo>),
    GameEventListeners(DebugGameEventListenerInfo),
    NeighborUpdates(BlockPos),
    GameEvents(DebugGameEventInfo),
}

impl DebugValue {
    pub fn subscription(&self) -> DebugSubscription {
        match self {
            Self::Bees(_) => DebugSubscription::Bees,
            Self::Brains(_) => DebugSubscription::Brains,
            Self::Breezes(_) => DebugSubscription::Breezes,
            Self::GoalSelectors(_) => DebugSubscription::GoalSelectors,
            Self::EntityPaths(_) => DebugSubscription::EntityPaths,
            Self::EntityBlockIntersections(_) => DebugSubscription::EntityBlockIntersections,
            Self::BeeHives(_) => DebugSubscription::BeeHives,
            Self::Pois(_) => DebugSubscription::Pois,
            Self::RedstoneWireOrientations(_) => DebugSubscription::RedstoneWireOrientations,
            Self::VillageSections => DebugSubscription::VillageSections,
            Self::Raids(_) => DebugSubscription::Raids,
            Self::Structures(_) => DebugSubscription::Structures,
            Self::GameEventListeners(_) => DebugSubscription::GameEventListeners,
            Self::NeighborUpdates(_) => DebugSubscription::NeighborUpdates,
            Self::GameEvents(_) => DebugSubscription::GameEvents,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugUpdate {
    pub subscription: DebugSubscription,
    pub value: Option<DebugValue>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DebugEvent {
    pub value: DebugValue,
}

#[derive(Default)]
pub struct ServerDebugSubscribers {
    enabled: RwLock<HashMap<DebugSubscription, Vec<PlayerId>>>,
}

impl ServerDebugSubscribers {
    /// Rebuild from the players owned by the region at this tick.
    pub fn tick<'a>(
        &self,
        players: impl IntoIterator<Item = (PlayerId, &'a BTreeSet<DebugSubscription>)>,
    ) {
        let mut enabled = self
            .enabled
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        enabled.values_mut().for_each(Vec::clear);
        for (player, subscriptions) in players {
            for &subscription in subscriptions {
                enabled.entry(subscription).or_default().push(player);
            }
        }
        enabled.retain(|_, players| !players.is_empty());
    }

    pub fn enabled_subscriptions(&self) -> BTreeSet<DebugSubscription> {
        self.enabled
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .copied()
            .collect()
    }

    pub fn has_any_subscriber_for(&self, subscription: DebugSubscription) -> bool {
        self.enabled
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&subscription)
    }

    pub fn broadcast_to_all<T>(
        &self,
        subscription: DebugSubscription,
        packet: &T,
        mut send: impl FnMut(PlayerId, &T),
    ) {
        let players = self
            .enabled
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&subscription)
            .cloned()
            .unwrap_or_default();
        for player in players {
            send(player, packet);
        }
    }

    pub fn has_required_permissions(
        running_in_ide: bool,
        singleplayer_owner: bool,
        operator: bool,
    ) -> bool {
        (running_in_ide && singleplayer_owner) || operator
    }
}
