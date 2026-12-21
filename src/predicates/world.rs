use super::bounds::bound;
use super::{
    DataComponentMatchers, Doubles, Ints, NbtPredicate, decode, holder_set, identifier, object,
    optional, string,
};
use crate::components::{
    ComponentValueCodec, DataComponentGetter,
    predicates::{HolderSet, PredicateContext},
};
use crate::nbt::Compound;
use crate::registry::BlockState;
use serde_json::Value;
use std::{cmp::Ordering, io};

pub type BlockPos = [i32; 3];
pub type Position = [f64; 3];

/// Read-only queries supplied by the owning level. Loaded-state queries
/// use its current chunk availability and must not acquire or load chunks.
pub trait WorldView {
    /// Acquire a read-only snapshot of a loaded position for a location check.
    fn snapshot_at(&self, _pos: BlockPos) -> Option<Box<dyn WorldView + '_>> {
        None
    }

    /// Apply the configured strict advancement dimension check.
    fn advancement_dimension(&self) -> &str;
    fn is_loaded(&self, pos: BlockPos) -> bool;
    fn block_state(&self, pos: BlockPos) -> &BlockState;
    fn fluid_state(&self, pos: BlockPos) -> &BlockState;
    fn block_entity(&self, pos: BlockPos) -> Option<&dyn BlockEntityView>;
    fn biome(&self, pos: BlockPos) -> &str;
    fn has_structure_piece(&self, pos: BlockPos, structures: &HolderSet) -> bool;
    fn is_smokey(&self, pos: BlockPos) -> bool;
    fn raw_brightness(&self, pos: BlockPos) -> i32;
    fn can_see_sky(&self, pos: BlockPos) -> bool;

    /// Supply the state definition's domain for a property.
    fn property_domain(
        &self,
        kind: StateKind,
        state: &BlockState,
        name: &str,
    ) -> Option<PropertyDomain<'_>>;
}

pub trait BlockEntityView {
    fn save_with_full_metadata(&self) -> Compound;
    fn components(&self) -> &dyn DataComponentGetter;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateKind {
    Block,
    Fluid,
}

#[derive(Clone, Copy, Debug)]
pub enum PropertyDomain<'a> {
    Integer {
        min: i32,
        max: i32,
    },
    Boolean,
    /// The allowed names in the declaring enum's ordinal order.
    Enum(&'a [&'a str]),
}

impl PropertyDomain<'_> {
    fn compare(self, actual: &str, expected: &str) -> Option<Ordering> {
        match self {
            Self::Integer { min, max } => {
                let expected: i32 = expected.parse().ok()?;
                (min..=max)
                    .contains(&expected)
                    .then_some(actual.parse::<i32>().ok()?.cmp(&expected))
            }
            Self::Boolean => Some(actual.parse::<bool>().ok()?.cmp(&expected.parse().ok()?)),
            Self::Enum(names) => {
                let index = |name| names.iter().position(|candidate| *candidate == name);
                Some(index(actual)?.cmp(&index(expected)?))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueMatcher {
    Exact(String),
    Range {
        min: Option<String>,
        max: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatePropertiesPredicate(pub Vec<(String, ValueMatcher)>);

impl StatePropertiesPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        object(value)?
            .iter()
            .map(|(name, value)| {
                let matcher = if let Some(exact) = value.as_str() {
                    ValueMatcher::Exact(exact.to_owned())
                } else {
                    let fields = object(value)?;
                    ValueMatcher::Range {
                        min: optional(fields, "min", decode)?,
                        max: optional(fields, "max", decode)?,
                    }
                };
                Ok((name.clone(), matcher))
            })
            .collect::<io::Result<_>>()
            .map(Self)
    }

    pub fn check_state(&self, state: &BlockState) -> Option<&str> {
        self.0
            .iter()
            .find(|(name, _)| !state.pairs().any(|(property, _)| property == name))
            .map(|(name, _)| name.as_str())
    }

    pub fn matches<'a>(
        &self,
        state: &BlockState,
        domain: impl Fn(&str) -> Option<PropertyDomain<'a>>,
    ) -> bool {
        self.0.iter().all(|(name, matcher)| {
            let Some((_, actual)) = state.pairs().find(|(property, _)| property == name) else {
                return false;
            };
            let compare = |expected| domain(name)?.compare(actual, expected);
            match matcher {
                ValueMatcher::Exact(expected) => compare(expected) == Some(Ordering::Equal),
                ValueMatcher::Range { min, max } => {
                    min.as_ref()
                        .is_none_or(|min| compare(min).is_some_and(|order| !order.is_lt()))
                        && max
                            .as_ref()
                            .is_none_or(|max| compare(max).is_some_and(|order| !order.is_gt()))
                }
            }
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct BlockPredicate {
    pub blocks: Option<HolderSet>,
    pub state: Option<StatePropertiesPredicate>,
    pub nbt: Option<NbtPredicate>,
    pub components: DataComponentMatchers,
}

impl BlockPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            blocks: optional(fields, "blocks", |value| {
                holder_set(value, "minecraft:block", codecs)
            })?,
            state: optional(fields, "state", StatePropertiesPredicate::from_json)?,
            nbt: optional(fields, "nbt", NbtPredicate::from_json)?,
            components: DataComponentMatchers::from_json(value, codecs)?,
        })
    }

    pub fn matches_state(
        &self,
        state: &BlockState,
        world: &dyn WorldView,
        context: &dyn PredicateContext,
    ) -> bool {
        self.blocks
            .as_ref()
            .is_none_or(|ids| ids.contains(context, "minecraft:block", &state.name))
            && self.state.as_ref().is_none_or(|predicate| {
                predicate.matches(state, |name| {
                    world.property_domain(StateKind::Block, state, name)
                })
            })
    }

    pub fn requires_nbt(&self) -> bool {
        self.nbt.is_some()
    }

    pub fn will_match_block_entity(&self) -> bool {
        self.requires_nbt()
            || !self.components.exact.is_empty()
            || !self.components.partial.is_empty()
    }

    pub fn matches_block_entity(
        &self,
        entity: Option<&dyn BlockEntityView>,
        context: &dyn PredicateContext,
    ) -> bool {
        self.nbt.as_ref().is_none_or(|nbt| {
            entity.is_some_and(|entity| nbt.matches_compound(&entity.save_with_full_metadata()))
        }) && (self.components.exact.is_empty() && self.components.partial.is_empty()
            || entity.is_some_and(|entity| self.components.matches(entity.components(), context)))
    }

    /// Canvas' BlockInWorld overload evaluates state and saved NBT.
    pub fn matches_block_in_world(
        &self,
        state: &BlockState,
        entity: Option<&dyn BlockEntityView>,
        world: &dyn WorldView,
        context: &dyn PredicateContext,
    ) -> bool {
        self.matches_state(state, world, context)
            && self.nbt.as_ref().is_none_or(|nbt| {
                entity.is_some_and(|entity| nbt.matches_compound(&entity.save_with_full_metadata()))
            })
    }

    pub fn matches(
        &self,
        world: &dyn WorldView,
        pos: BlockPos,
        context: &dyn PredicateContext,
    ) -> bool {
        world.is_loaded(pos)
            && self.matches_state(world.block_state(pos), world, context)
            && (!self.will_match_block_entity()
                || self.matches_block_entity(world.block_entity(pos), context))
    }
}

#[derive(Clone, Debug, Default)]
pub struct FluidPredicate {
    pub fluids: Option<HolderSet>,
    pub state: Option<StatePropertiesPredicate>,
}

impl FluidPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            fluids: optional(fields, "fluids", |value| {
                holder_set(value, "minecraft:fluid", codecs)
            })?,
            state: optional(fields, "state", StatePropertiesPredicate::from_json)?,
        })
    }

    pub fn matches(
        &self,
        world: &dyn WorldView,
        pos: BlockPos,
        context: &dyn PredicateContext,
    ) -> bool {
        if !world.is_loaded(pos) {
            return false;
        }
        let state = world.fluid_state(pos);
        self.fluids
            .as_ref()
            .is_none_or(|ids| ids.contains(context, "minecraft:fluid", &state.name))
            && self.state.as_ref().is_none_or(|predicate| {
                predicate.matches(state, |name| {
                    world.property_domain(StateKind::Fluid, state, name)
                })
            })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LightPredicate {
    pub light: Ints,
}

impl LightPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        Ok(Self {
            light: bound(object(value)?, "light")?,
        })
    }

    pub fn matches(&self, world: &dyn WorldView, pos: BlockPos) -> bool {
        world.is_loaded(pos) && self.light.matches(world.raw_brightness(pos))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PositionPredicate {
    pub x: Doubles,
    pub y: Doubles,
    pub z: Doubles,
}

impl PositionPredicate {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            x: bound(fields, "x")?,
            y: bound(fields, "y")?,
            z: bound(fields, "z")?,
        })
    }

    pub fn matches(&self, [x, y, z]: Position) -> bool {
        self.x.matches(x) && self.y.matches(y) && self.z.matches(z)
    }
}

#[derive(Clone, Debug, Default)]
pub struct LocationPredicate {
    pub position: Option<PositionPredicate>,
    pub biomes: Option<HolderSet>,
    pub structures: Option<HolderSet>,
    pub dimension: Option<String>,
    pub smokey: Option<bool>,
    pub light: Option<LightPredicate>,
    pub block: Option<BlockPredicate>,
    pub fluid: Option<FluidPredicate>,
    pub can_see_sky: Option<bool>,
}

impl LocationPredicate {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            position: optional(fields, "position", PositionPredicate::from_json)?,
            biomes: optional(fields, "biomes", |value| {
                holder_set(value, "minecraft:worldgen/biome", codecs)
            })?,
            structures: optional(fields, "structures", |value| {
                holder_set(value, "minecraft:worldgen/structure", codecs)
            })?,
            dimension: optional(fields, "dimension", |value| identifier(string(value)?))?,
            smokey: optional(fields, "smokey", decode)?,
            light: optional(fields, "light", LightPredicate::from_json)?,
            block: optional(fields, "block", |value| {
                BlockPredicate::from_json(value, codecs)
            })?,
            fluid: optional(fields, "fluid", |value| {
                FluidPredicate::from_json(value, codecs)
            })?,
            can_see_sky: optional(fields, "can_see_sky", decode)?,
        })
    }

    pub fn matches(
        &self,
        world: &dyn WorldView,
        position: Position,
        context: &dyn PredicateContext,
    ) -> bool {
        if self.position.is_some_and(|p| !p.matches(position))
            || self
                .dimension
                .as_deref()
                .is_some_and(|id| id != world.advancement_dimension())
        {
            return false;
        }
        let pos = position.map(|value| {
            let truncated = value as i32;
            if value < f64::from(truncated) {
                truncated.wrapping_sub(1)
            } else {
                truncated
            }
        });
        let snapshot = world.snapshot_at(pos);
        let world = snapshot.as_deref().unwrap_or(world);
        let loaded = world.is_loaded(pos);
        self.biomes.as_ref().is_none_or(|ids| {
            loaded && ids.contains(context, "minecraft:worldgen/biome", world.biome(pos))
        }) && self
            .structures
            .as_ref()
            .is_none_or(|ids| loaded && world.has_structure_piece(pos, ids))
            && self
                .smokey
                .is_none_or(|value| loaded && value == world.is_smokey(pos))
            && self
                .light
                .is_none_or(|predicate| predicate.matches(world, pos))
            && self
                .block
                .as_ref()
                .is_none_or(|predicate| predicate.matches(world, pos, context))
            && self
                .fluid
                .as_ref()
                .is_none_or(|predicate| predicate.matches(world, pos, context))
            && self
                .can_see_sky
                .is_none_or(|value| value == world.can_see_sky(pos))
    }
}
