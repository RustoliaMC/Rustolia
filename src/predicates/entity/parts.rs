use super::{EntityContext, EntityPredicate, EntityView, EquipmentSlot};
use crate::components::{
    ComponentValueCodec, DataComponentExactPredicate,
    predicates::{BoundNumber, HolderSet, SinglePredicate},
};
use crate::predicates::{
    DataComponentMatchers, DistancePredicate, Doubles, Ints, ItemPredicate, LocationPredicate,
    MobEffectsPredicate, NbtPredicate, SlotsPredicate, bounds::bound, decode, holder_set, invalid,
    object, optional, string, world::Position,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{io, num::NonZeroU32};

#[derive(Clone, Debug)]
pub struct EntityTypePredicate(pub HolderSet);

impl EntityTypePredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        holder_set(value, "minecraft:entity_type", codecs).map(Self)
    }

    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        self.0.contains(
            context.components,
            "minecraft:entity_type",
            entity.entity_type(),
        )
    }
}

macro_rules! wrapper {
    ($name:ident, $inner:ty) => {
        #[derive(Clone, Debug)]
        pub struct $name(pub $inner);
        impl $name {
            pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
                <$inner>::from_json(value, codecs).map(Self)
            }
        }
    };
}

wrapper!(EntityLocationPredicate, LocationPredicate);
wrapper!(SteppingOnPredicate, LocationPredicate);
wrapper!(MovementAffectedByPredicate, LocationPredicate);
wrapper!(EntityEffectsPredicate, MobEffectsPredicate);
wrapper!(EntitySlotsPredicate, SlotsPredicate);
wrapper!(
    EntityExactDataComponentsPredicate,
    DataComponentExactPredicate
);
wrapper!(VehiclePredicate, EntityPredicate);
wrapper!(PassengerPredicate, EntityPredicate);
wrapper!(TargetedEntityPredicate, EntityPredicate);

fn center(pos: [i32; 3]) -> Position {
    pos.map(|value| f64::from(value) + 0.5)
}

impl EntityLocationPredicate {
    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        self.0
            .matches(context.world, entity.position(), context.components)
    }
}

impl SteppingOnPredicate {
    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        entity.flags().on_ground
            && self.0.matches(
                context.world,
                center(entity.stepping_on()),
                context.components,
            )
    }
}

impl MovementAffectedByPredicate {
    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        self.0.matches(
            context.world,
            center(entity.movement_affected_by()),
            context.components,
        )
    }
}

impl EntityEffectsPredicate {
    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        entity
            .living()
            .is_some_and(|living| self.0.matches(|id| living.effect(id)))
    }
}

impl EntitySlotsPredicate {
    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        self.0.matches(|id| entity.slot(id), context.components)
    }
}

impl EntityExactDataComponentsPredicate {
    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        self.0.matches(entity.components())
    }
}

#[derive(Clone, Debug)]
pub struct EntityPartialComponentsPredicate(pub Vec<SinglePredicate>);

impl EntityPartialComponentsPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        object(value)?;
        let fields = Map::from_iter([("predicates".to_owned(), value.clone())]);
        Ok(Self(
            DataComponentMatchers::from_json(&Value::Object(fields), codecs)?.partial,
        ))
    }

    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        self.0
            .iter()
            .all(|p| p.predicate.matches(entity.components(), context.components))
    }
}

impl VehiclePredicate {
    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        self.0.matches(context, entity.vehicle())
    }
}

impl PassengerPredicate {
    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        entity
            .passengers()
            .iter()
            .any(|&passenger| self.0.matches(context, Some(passenger)))
    }
}

impl TargetedEntityPredicate {
    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        self.0.matches(context, entity.mob_target())
    }
}

#[derive(Clone, Debug)]
pub struct DistanceToPlayerPredicate(pub DistancePredicate);

impl DistanceToPlayerPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        DistancePredicate::from_json(value).map(Self)
    }

    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        context
            .origin
            .is_some_and(|origin| self.0.matches(origin, entity.position()))
    }
}

#[derive(Clone, Debug, Default)]
pub struct MovementPredicate {
    pub x: Doubles,
    pub y: Doubles,
    pub z: Doubles,
    pub speed: Doubles,
    pub horizontal_speed: Doubles,
    pub vertical_speed: Doubles,
    pub fall_distance: Doubles,
}

impl MovementPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            x: bound(fields, "x")?,
            y: bound(fields, "y")?,
            z: bound(fields, "z")?,
            speed: bound(fields, "speed")?,
            horizontal_speed: bound(fields, "horizontal_speed")?,
            vertical_speed: bound(fields, "vertical_speed")?,
            fall_distance: bound(fields, "fall_distance")?,
        })
    }

    pub fn matches_movement(&self, [x, y, z]: Position, fall_distance: f64) -> bool {
        self.x.matches(x)
            && self.y.matches(y)
            && self.z.matches(z)
            && self.speed.matches_squared(x * x + y * y + z * z)
            && self.horizontal_speed.matches_squared(x * x + z * z)
            && self.vertical_speed.matches(y.abs())
            && self.fall_distance.matches(fall_distance)
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        self.matches_movement(
            entity.known_movement().map(|axis| axis * 20.0),
            entity.fall_distance(),
        )
    }
}

#[derive(Clone, Debug)]
pub struct EntityNbtPredicate(pub NbtPredicate);

impl EntityNbtPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        NbtPredicate::from_json(value).map(Self)
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        let mut nbt = entity.save_without_id();
        if let Some(selected_item) = entity.selected_item_nbt() {
            nbt.insert(NbtPredicate::SELECTED_ITEM_TAG, selected_item);
        }
        self.0.matches_compound(&nbt)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct EntityFlagsPredicate {
    pub is_on_ground: Option<bool>,
    pub is_on_fire: Option<bool>,
    pub is_sneaking: Option<bool>,
    pub is_sprinting: Option<bool>,
    pub is_swimming: Option<bool>,
    pub is_flying: Option<bool>,
    pub is_baby: Option<bool>,
    pub is_in_water: Option<bool>,
    pub is_fall_flying: Option<bool>,
}

impl EntityFlagsPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        object(value)?;
        decode(value)
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        let flags = entity.flags();
        let living = entity.living();
        [
            (self.is_on_ground, flags.on_ground),
            (self.is_on_fire, flags.on_fire),
            (self.is_sneaking, flags.crouching),
            (self.is_sprinting, flags.sprinting),
            (self.is_swimming, flags.swimming),
            (self.is_in_water, flags.in_water),
        ]
        .into_iter()
        .all(|(expected, actual)| expected.is_none_or(|value| value == actual))
            && self.is_flying.is_none_or(|value| {
                value
                    == living.is_some_and(|living| {
                        living.is_fall_flying()
                            || entity
                                .player()
                                .is_some_and(|player| player.abilities_flying())
                    })
            })
            && self
                .is_fall_flying
                .is_none_or(|value| living.is_none_or(|living| value == living.is_fall_flying()))
            && self
                .is_baby
                .is_none_or(|value| living.is_none_or(|living| value == living.is_baby()))
    }
}

#[derive(Clone, Debug, Default)]
pub struct EntityEquipmentPredicate {
    pub head: Option<ItemPredicate>,
    pub chest: Option<ItemPredicate>,
    pub legs: Option<ItemPredicate>,
    pub feet: Option<ItemPredicate>,
    pub body: Option<ItemPredicate>,
    pub mainhand: Option<ItemPredicate>,
    pub offhand: Option<ItemPredicate>,
}

impl EntityEquipmentPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        let item = |name| {
            optional(fields, name, |value| {
                ItemPredicate::from_json(value, codecs)
            })
        };
        Ok(Self {
            head: item("head")?,
            chest: item("chest")?,
            legs: item("legs")?,
            feet: item("feet")?,
            body: item("body")?,
            mainhand: item("mainhand")?,
            offhand: item("offhand")?,
        })
    }

    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        entity.living().is_some_and(|living| {
            [
                (EquipmentSlot::Head, &self.head),
                (EquipmentSlot::Chest, &self.chest),
                (EquipmentSlot::Legs, &self.legs),
                (EquipmentSlot::Feet, &self.feet),
                (EquipmentSlot::Body, &self.body),
                (EquipmentSlot::Mainhand, &self.mainhand),
                (EquipmentSlot::Offhand, &self.offhand),
            ]
            .into_iter()
            .all(|(slot, predicate)| {
                predicate.as_ref().is_none_or(|predicate| {
                    living
                        .equipment(slot)
                        .matches(predicate, context.components)
                })
            })
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PeriodicEntityTickPredicate(NonZeroU32);

impl PeriodicEntityTickPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let period = i32::decode_bound(value)?;
        u32::try_from(period)
            .ok()
            .and_then(NonZeroU32::new)
            .map(Self)
            .ok_or_else(|| invalid("periodic_tick must be positive"))
    }

    pub fn period(self) -> u32 {
        self.0.get()
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        entity.tick_count() % self.0.get() as i32 == 0
    }
}

#[derive(Clone, Debug)]
pub struct TeamPredicate(pub String);

impl TeamPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        Ok(Self(string(value)?.to_owned()))
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        entity.team() == Some(&self.0)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct EntityTagPredicate {
    pub any_of: Option<Vec<String>>,
    pub all_of: Option<Vec<String>>,
    pub none_of: Option<Vec<String>>,
}

impl EntityTagPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        object(value)?;
        decode(value)
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        self.any_of
            .as_ref()
            .is_none_or(|tags| tags.iter().any(|tag| entity.has_tag(tag)))
            && self
                .none_of
                .as_ref()
                .is_none_or(|tags| tags.iter().all(|tag| !entity.has_tag(tag)))
            && self
                .all_of
                .as_ref()
                .is_none_or(|tags| tags.iter().all(|tag| entity.has_tag(tag)))
    }
}

#[derive(Clone, Debug, Default)]
pub struct LightningBoltPredicate {
    pub blocks_set_on_fire: Ints,
    pub entity_struck: Option<EntityPredicate>,
}

impl LightningBoltPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            blocks_set_on_fire: bound(fields, "blocks_set_on_fire")?,
            entity_struck: optional(fields, "entity_struck", |value| {
                EntityPredicate::from_json(value, codecs)
            })?,
        })
    }

    pub fn matches(&self, entity: &dyn EntityView, context: &EntityContext<'_>) -> bool {
        entity.lightning().is_some_and(|bolt| {
            self.blocks_set_on_fire.matches(bolt.blocks_set_on_fire)
                && self.entity_struck.as_ref().is_none_or(|predicate| {
                    bolt.hit_entities
                        .iter()
                        .any(|&target| predicate.matches(context, Some(target)))
                })
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FishingHookPredicate {
    pub in_open_water: Option<bool>,
}

impl FishingHookPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        Ok(Self {
            in_open_water: optional(object(value)?, "in_open_water", decode)?,
        })
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        self.in_open_water
            .is_none_or(|value| entity.fishing_hook_open_water() == Some(value))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CubeMobPredicate {
    pub size: Ints,
}

impl CubeMobPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        Ok(Self {
            size: bound(object(value)?, "size")?,
        })
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        entity
            .cube_size()
            .is_some_and(|size| self.size.matches(size))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RaiderPredicate {
    pub has_raid: bool,
    pub is_captain: bool,
}

impl RaiderPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            has_raid: optional(fields, "has_raid", decode)?.unwrap_or_default(),
            is_captain: optional(fields, "is_captain", decode)?.unwrap_or_default(),
        })
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        entity.raider().is_some_and(|raider| {
            raider.has_raid == self.has_raid && raider.is_captain == self.is_captain
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SheepPredicate {
    pub sheared: Option<bool>,
}

impl SheepPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        Ok(Self {
            sheared: optional(object(value)?, "sheared", decode)?,
        })
    }

    pub fn matches(&self, entity: &dyn EntityView, _: &EntityContext<'_>) -> bool {
        entity
            .sheep_sheared()
            .is_some_and(|sheared| self.sheared.is_none_or(|value| value == sheared))
    }
}
