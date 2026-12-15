//! Registry-dispatched entity predicates and the server views they query.

mod parts;
mod player;

pub use parts::*;
pub use player::*;

use super::{
    identifier, invalid,
    item::ItemView,
    object,
    values::MobEffectInstance,
    world::{BlockPos, Position, WorldView},
};
use crate::components::{ComponentValueCodec, DataComponentGetter, predicates::PredicateContext};
use crate::nbt::{Compound, Tag};
use serde_json::Value;
use std::{collections::HashSet, io};

pub struct EntityContext<'a> {
    pub world: &'a dyn WorldView,
    pub components: &'a dyn PredicateContext,
    pub origin: Option<Position>,
}

pub trait EntityView {
    fn entity_type(&self) -> &str;
    fn position(&self) -> Position;
    fn components(&self) -> &dyn DataComponentGetter;
    fn flags(&self) -> EntityFlags;
    fn known_movement(&self) -> Position;
    fn fall_distance(&self) -> f64;
    fn tick_count(&self) -> i32;
    fn stepping_on(&self) -> BlockPos;
    fn movement_affected_by(&self) -> BlockPos;

    /// Serialize the entity as for Canvas' saveWithoutId.
    fn save_without_id(&self) -> Compound;
    /// Provide ItemStack.CODEC data for a player's nonempty selected stack.
    fn selected_item_nbt(&self) -> Option<Tag> {
        None
    }

    fn living(&self) -> Option<&dyn LivingEntityView> {
        None
    }
    fn player(&self) -> Option<&dyn PlayerView> {
        None
    }
    fn vehicle(&self) -> Option<&dyn EntityView> {
        None
    }
    fn passengers(&self) -> &[&dyn EntityView] {
        &[]
    }
    fn mob_target(&self) -> Option<&dyn EntityView> {
        None
    }
    fn team(&self) -> Option<&str> {
        None
    }
    fn has_tag(&self, _tag: &str) -> bool {
        false
    }
    fn slot(&self, _index: u16) -> Option<ItemView<'_>> {
        None
    }

    fn cube_size(&self) -> Option<i32> {
        None
    }
    fn fishing_hook_open_water(&self) -> Option<bool> {
        None
    }
    fn lightning(&self) -> Option<LightningView<'_>> {
        None
    }
    fn raider(&self) -> Option<RaiderView> {
        None
    }
    fn sheep_sheared(&self) -> Option<bool> {
        None
    }
}

pub trait LivingEntityView {
    fn effect(&self, id: &str) -> Option<MobEffectInstance>;
    fn equipment(&self, slot: EquipmentSlot) -> ItemView<'_>;
    fn is_fall_flying(&self) -> bool;
    fn is_baby(&self) -> bool;
}

#[derive(Clone, Copy, Debug)]
pub enum EquipmentSlot {
    Head,
    Chest,
    Legs,
    Feet,
    Body,
    Mainhand,
    Offhand,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EntityFlags {
    pub on_ground: bool,
    pub on_fire: bool,
    pub crouching: bool,
    pub sprinting: bool,
    pub swimming: bool,
    pub in_water: bool,
}

pub struct LightningView<'a> {
    pub blocks_set_on_fire: i32,
    pub hit_entities: &'a [&'a dyn EntityView],
}

#[derive(Clone, Copy, Debug)]
pub struct RaiderView {
    pub has_raid: bool,
    pub is_captain: bool,
}

#[derive(Clone, Debug, Default)]
pub struct EntityPredicate {
    parts: Vec<EntitySubPredicate>,
}

impl EntityPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let parts = object(value)?
            .iter()
            .map(|(key, value)| EntitySubPredicates::decode(&identifier(key)?, value, codecs))
            .collect::<io::Result<Vec<_>>>()?;
        Self::from_parts(parts)
    }

    pub fn from_parts(parts: impl IntoIterator<Item = EntitySubPredicate>) -> io::Result<Self> {
        let mut seen = HashSet::new();
        let mut parts: Vec<_> = parts.into_iter().collect();
        for part in &parts {
            if !seen.insert(part.id()) {
                return Err(invalid(format!("duplicate entity predicate {}", part.id())));
            }
        }
        parts.sort_by_key(EntitySubPredicate::match_order);
        Ok(Self { parts })
    }

    pub fn parts(&self) -> &[EntitySubPredicate] {
        &self.parts
    }

    pub fn matches(&self, context: &EntityContext<'_>, entity: Option<&dyn EntityView>) -> bool {
        entity.is_some_and(|entity| self.parts.iter().all(|part| part.matches(entity, context)))
    }
}

/// The built-in entity sub-predicate registry.
pub struct EntitySubPredicates;

macro_rules! entity_sub_predicates {
    ($($id:literal => $variant:ident($ty:ty), $decode:expr;)+) => {
        #[derive(Clone, Debug)]
        pub enum EntitySubPredicate {
            $($variant($ty),)+
        }

        impl EntitySubPredicate {
            pub fn id(&self) -> &'static str {
                match self {
                    $(Self::$variant(_) => concat!("minecraft:", $id),)+
                }
            }

            pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
                match self {
                    $(Self::$variant(predicate) => predicate.matches(entity, context),)+
                }
            }
        }

        impl EntitySubPredicates {
            pub const IDS: &[&str] = &[$(concat!("minecraft:", $id),)+];

            fn decode(id: &str, value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<EntitySubPredicate> {
                match id {
                    $(concat!("minecraft:", $id) => ($decode)(value, codecs).map(EntitySubPredicate::$variant),)+
                    _ => Err(invalid(format!("unknown entity predicate {id}"))),
                }
            }
        }
    };
}

entity_sub_predicates! {
    "entity_type" => Type(EntityTypePredicate), EntityTypePredicate::from_json;
    "location" => Location(EntityLocationPredicate), EntityLocationPredicate::from_json;
    "stepping_on" => SteppingOn(SteppingOnPredicate), SteppingOnPredicate::from_json;
    "movement_affected_by" => MovementAffectedBy(MovementAffectedByPredicate), MovementAffectedByPredicate::from_json;
    "distance" => Distance(DistanceToPlayerPredicate), |v, _| DistanceToPlayerPredicate::from_json(v);
    "movement" => Movement(MovementPredicate), |v, _| MovementPredicate::from_json(v);
    "effects" => Effects(EntityEffectsPredicate), EntityEffectsPredicate::from_json;
    "nbt" => Nbt(EntityNbtPredicate), |v, _| EntityNbtPredicate::from_json(v);
    "flags" => Flags(EntityFlagsPredicate), |v, _| EntityFlagsPredicate::from_json(v);
    "equipment" => Equipment(Box<EntityEquipmentPredicate>), |v, c| EntityEquipmentPredicate::from_json(v, c).map(Box::new);
    "periodic_tick" => PeriodicTick(PeriodicEntityTickPredicate), |v, _| PeriodicEntityTickPredicate::from_json(v);
    "vehicle" => Vehicle(VehiclePredicate), VehiclePredicate::from_json;
    "passenger" => Passenger(PassengerPredicate), PassengerPredicate::from_json;
    "targeted_entity" => TargetedEntity(TargetedEntityPredicate), TargetedEntityPredicate::from_json;
    "team" => Team(TeamPredicate), |v, _| TeamPredicate::from_json(v);
    "slots" => Slots(EntitySlotsPredicate), EntitySlotsPredicate::from_json;
    "components" => Components(EntityExactDataComponentsPredicate), EntityExactDataComponentsPredicate::from_json;
    "predicates" => Predicates(EntityPartialComponentsPredicate), EntityPartialComponentsPredicate::from_json;
    "entity_tags" => Tags(EntityTagPredicate), |v, _| EntityTagPredicate::from_json(v);
    "type_specific/lightning" => Lightning(LightningBoltPredicate), LightningBoltPredicate::from_json;
    "type_specific/fishing_hook" => FishingHook(FishingHookPredicate), |v, _| FishingHookPredicate::from_json(v);
    "type_specific/player" => Player(Box<PlayerPredicate>), |v, c| PlayerPredicate::from_json(v, c).map(Box::new);
    "type_specific/cube_mob" => CubeMob(CubeMobPredicate), |v, _| CubeMobPredicate::from_json(v);
    "type_specific/raider" => Raider(RaiderPredicate), |v, _| RaiderPredicate::from_json(v);
    "type_specific/sheep" => Sheep(SheepPredicate), |v, _| SheepPredicate::from_json(v);
}

impl EntitySubPredicate {
    fn match_order(&self) -> i8 {
        match self {
            Self::Type(_) => -1,
            Self::Vehicle(_)
            | Self::Passenger(_)
            | Self::TargetedEntity(_)
            | Self::Lightning(_)
            | Self::Player(_) => 1,
            Self::Nbt(_) => 2,
            _ => 0,
        }
    }
}
