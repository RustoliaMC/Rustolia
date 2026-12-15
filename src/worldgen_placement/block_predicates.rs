//! Block predicate dispatch and evaluation against a level accessor.

use super::anchor::VerticalAnchor;
use super::codec::*;
use super::context::PredicateWorld;
use crate::components::{NbtValues, predicates::HolderSet};
use crate::phys::{BlockPos, Direction};
use crate::registry::BlockState;
use serde_json::{Value, json};
use std::io;

const BLOCK: &str = "minecraft:block";
const FLUID: &str = "minecraft:fluid";
const BIOME: &str = "minecraft:worldgen/biome";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockPredicateType {
    AllOf,
    AnyOf,
    Not,
    True,
    MatchingBlocks,
    MatchingBlockTag,
    MatchingFluids,
    MatchingBiomes,
    HasSturdyFace,
    HeightRange,
    InsideWorldBounds,
    Replaceable,
    Solid,
    Unobstructed,
    WouldSurvive,
    VolumeMatch,
}

impl BlockPredicateType {
    pub const fn id(self) -> &'static str {
        match self {
            Self::AllOf => "minecraft:all_of",
            Self::AnyOf => "minecraft:any_of",
            Self::Not => "minecraft:not",
            Self::True => "minecraft:true",
            Self::MatchingBlocks => "minecraft:matching_blocks",
            Self::MatchingBlockTag => "minecraft:matching_block_tag",
            Self::MatchingFluids => "minecraft:matching_fluids",
            Self::MatchingBiomes => "minecraft:matching_biomes",
            Self::HasSturdyFace => "minecraft:has_sturdy_face",
            Self::HeightRange => "minecraft:height_range",
            Self::InsideWorldBounds => "minecraft:inside_world_bounds",
            Self::Replaceable => "minecraft:replaceable",
            Self::Solid => "minecraft:solid",
            Self::Unobstructed => "minecraft:unobstructed",
            Self::WouldSurvive => "minecraft:would_survive",
            Self::VolumeMatch => "minecraft:volume_match",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockPredicate {
    AllOf(Vec<Self>),
    AnyOf(Vec<Self>),
    Not(Box<Self>),
    True,
    MatchingBlocks {
        offset: BlockPos,
        blocks: HolderSet,
    },
    MatchingBlockTag {
        offset: BlockPos,
        tag: String,
    },
    MatchingFluids {
        offset: BlockPos,
        fluids: HolderSet,
    },
    MatchingBiomes(HolderSet),
    HasSturdyFace {
        offset: BlockPos,
        direction: Direction,
    },
    HeightRange {
        min_inclusive: VerticalAnchor,
        max_inclusive: VerticalAnchor,
    },
    InsideWorldBounds(BlockPos),
    Replaceable(BlockPos),
    Solid(BlockPos),
    Unobstructed(BlockPos),
    WouldSurvive {
        offset: BlockPos,
        state: BlockState,
    },
    VolumeMatch {
        min: BlockPos,
        max: BlockPos,
        predicate: Box<Self>,
    },
}

impl BlockPredicate {
    pub const fn predicate_type(&self) -> BlockPredicateType {
        match self {
            Self::AllOf(_) => BlockPredicateType::AllOf,
            Self::AnyOf(_) => BlockPredicateType::AnyOf,
            Self::Not(_) => BlockPredicateType::Not,
            Self::True => BlockPredicateType::True,
            Self::MatchingBlocks { .. } => BlockPredicateType::MatchingBlocks,
            Self::MatchingBlockTag { .. } => BlockPredicateType::MatchingBlockTag,
            Self::MatchingFluids { .. } => BlockPredicateType::MatchingFluids,
            Self::MatchingBiomes(_) => BlockPredicateType::MatchingBiomes,
            Self::HasSturdyFace { .. } => BlockPredicateType::HasSturdyFace,
            Self::HeightRange { .. } => BlockPredicateType::HeightRange,
            Self::InsideWorldBounds(_) => BlockPredicateType::InsideWorldBounds,
            Self::Replaceable(_) => BlockPredicateType::Replaceable,
            Self::Solid(_) => BlockPredicateType::Solid,
            Self::Unobstructed(_) => BlockPredicateType::Unobstructed,
            Self::WouldSurvive { .. } => BlockPredicateType::WouldSurvive,
            Self::VolumeMatch { .. } => BlockPredicateType::VolumeMatch,
        }
    }

    pub fn from_json(value: &Value) -> io::Result<Self> {
        Self::from_json_with(value, &NbtValues)
    }

    /// Supply a registry to resolve holder and holder-set IDs during decoding.
    pub fn from_json_with(value: &Value, codecs: &impl PlacementValueCodec) -> io::Result<Self> {
        let fields = object(value)?;
        let offset = || optional(fields, "offset", [0; 3], bounded_offset);
        let predicate = |key| Self::from_json_with(field(fields, key)?, codecs).map(Box::new);
        let id = dispatch(fields)?;
        match id.as_str() {
            "minecraft:all_of" | "minecraft:any_of" => {
                let children = list(field(fields, "predicates")?)?
                    .iter()
                    .map(|value| Self::from_json_with(value, codecs))
                    .collect::<io::Result<_>>()?;
                Ok(if id == "minecraft:all_of" {
                    Self::AllOf(children)
                } else {
                    Self::AnyOf(children)
                })
            }
            "minecraft:not" => Ok(Self::Not(predicate("predicate")?)),
            "minecraft:true" => Ok(Self::True),
            "minecraft:matching_blocks" => Ok(Self::MatchingBlocks {
                offset: offset()?,
                blocks: holder_set(field(fields, "blocks")?, BLOCK, codecs)?,
            }),
            "minecraft:matching_block_tag" => Ok(Self::MatchingBlockTag {
                offset: offset()?,
                tag: identifier(field(fields, "tag")?)?,
            }),
            "minecraft:matching_fluids" => Ok(Self::MatchingFluids {
                offset: offset()?,
                fluids: holder_set(field(fields, "fluids")?, FLUID, codecs)?,
            }),
            "minecraft:matching_biomes" => Ok(Self::MatchingBiomes(holder_set(
                field(fields, "biomes")?,
                BIOME,
                codecs,
            )?)),
            "minecraft:has_sturdy_face" => Ok(Self::HasSturdyFace {
                offset: offset()?,
                direction: direction(field(fields, "direction")?)?,
            }),
            "minecraft:height_range" => Ok(Self::HeightRange {
                min_inclusive: VerticalAnchor::from_json(field(fields, "min_inclusive")?)?,
                max_inclusive: VerticalAnchor::from_json(field(fields, "max_inclusive")?)?,
            }),
            "minecraft:inside_world_bounds" => Ok(Self::InsideWorldBounds(offset()?)),
            "minecraft:replaceable" => Ok(Self::Replaceable(offset()?)),
            "minecraft:solid" => Ok(Self::Solid(offset()?)),
            "minecraft:unobstructed" => Ok(Self::Unobstructed(optional(
                fields, "offset", [0; 3], position,
            )?)),
            "minecraft:would_survive" => Ok(Self::WouldSurvive {
                offset: offset()?,
                state: block_state(field(fields, "state")?, codecs)?,
            }),
            "minecraft:volume_match" => {
                let min = bounded_offset(field(fields, "min")?)?;
                let max = bounded_offset(field(fields, "max")?)?;
                if min.into_iter().zip(max).any(|(a, b)| a > b) {
                    return Err(invalid("min bound cannot be larger than max bound"));
                }
                Ok(Self::VolumeMatch {
                    min,
                    max,
                    predicate: predicate("match")?,
                })
            }
            _ => Err(invalid(format!("unknown block predicate {id}"))),
        }
    }

    pub fn to_json(&self) -> Value {
        let id = self.predicate_type().id();
        let with_offset =
            |offset, fields: Vec<_>| typed(id, offset_field(offset).into_iter().chain(fields));
        match self {
            Self::AllOf(children) | Self::AnyOf(children) => typed(
                id,
                [(
                    "predicates",
                    Value::Array(children.iter().map(Self::to_json).collect()),
                )],
            ),
            Self::Not(predicate) => typed(id, [("predicate", predicate.to_json())]),
            Self::True => typed(id, []),
            Self::MatchingBlocks { offset, blocks } => {
                with_offset(*offset, vec![("blocks", holder_set_json(blocks))])
            }
            Self::MatchingBlockTag { offset, tag } => {
                with_offset(*offset, vec![("tag", json!(tag))])
            }
            Self::MatchingFluids { offset, fluids } => {
                with_offset(*offset, vec![("fluids", holder_set_json(fluids))])
            }
            Self::MatchingBiomes(biomes) => typed(id, [("biomes", holder_set_json(biomes))]),
            Self::HasSturdyFace { offset, direction } => with_offset(
                *offset,
                vec![("direction", json!(direction_name(*direction)))],
            ),
            Self::HeightRange {
                min_inclusive,
                max_inclusive,
            } => typed(
                id,
                [
                    ("min_inclusive", min_inclusive.to_json()),
                    ("max_inclusive", max_inclusive.to_json()),
                ],
            ),
            Self::InsideWorldBounds(offset)
            | Self::Replaceable(offset)
            | Self::Solid(offset)
            | Self::Unobstructed(offset) => typed(id, offset_field(*offset)),
            Self::WouldSurvive { offset, state } => {
                with_offset(*offset, vec![("state", block_state_json(state))])
            }
            Self::VolumeMatch {
                min,
                max,
                predicate,
            } => typed(
                id,
                [
                    ("min", json!(min)),
                    ("max", json!(max)),
                    ("match", predicate.to_json()),
                ],
            ),
        }
    }

    pub fn test(&self, world: &dyn PredicateWorld, origin: BlockPos) -> bool {
        match self {
            Self::AllOf(children) => children
                .iter()
                .all(|predicate| predicate.test(world, origin)),
            Self::AnyOf(children) => children
                .iter()
                .any(|predicate| predicate.test(world, origin)),
            Self::Not(predicate) => !predicate.test(world, origin),
            Self::True => true,
            Self::MatchingBlocks { offset, blocks } => contains(
                blocks,
                world,
                BLOCK,
                world.block_at(add(origin, *offset)).block,
            ),
            Self::MatchingBlockTag { offset, tag } => {
                world.in_tag(BLOCK, tag, world.block_at(add(origin, *offset)).block)
            }
            Self::MatchingFluids { offset, fluids } => contains(
                fluids,
                world,
                FLUID,
                world.block_at(add(origin, *offset)).fluid,
            ),
            Self::MatchingBiomes(biomes) => contains(biomes, world, BIOME, world.biome_at(origin)),
            Self::HasSturdyFace { offset, direction } => {
                world.has_sturdy_face(add(origin, *offset), *direction)
            }
            Self::HeightRange {
                min_inclusive,
                max_inclusive,
            } => {
                let height = world.predicate_height();
                (min_inclusive.resolve(height)..=max_inclusive.resolve(height)).contains(&origin[1])
            }
            Self::InsideWorldBounds(offset) => {
                world.inside_build_height(origin[1].wrapping_add(offset[1]))
            }
            Self::Replaceable(offset) => world.block_at(add(origin, *offset)).replaceable,
            Self::Solid(offset) => world.block_at(add(origin, *offset)).solid,
            // Canvas serializes this offset but checks the shape at the original position.
            Self::Unobstructed(_) => world.is_unobstructed(origin),
            Self::WouldSurvive { offset, state } => {
                world.would_survive(state, add(origin, *offset))
            }
            Self::VolumeMatch {
                min,
                max,
                predicate,
            } => {
                for x in min[0]..=max[0] {
                    for z in min[2]..=max[2] {
                        for y in min[1]..=max[1] {
                            if !predicate.test(world, add(origin, [x, y, z])) {
                                return false;
                            }
                        }
                    }
                }
                true
            }
        }
    }
}

fn contains(set: &HolderSet, world: &dyn PredicateWorld, registry: &str, id: &str) -> bool {
    match set {
        HolderSet::Direct(ids) => ids.iter().any(|entry| entry == id),
        HolderSet::Tag(tag) => world.in_tag(registry, tag, id),
    }
}

fn offset_field(offset: BlockPos) -> Option<(&'static str, Value)> {
    (offset != [0; 3]).then(|| ("offset", json!(offset)))
}

fn block_state(value: &Value, codecs: &impl PlacementValueCodec) -> io::Result<BlockState> {
    let (name, properties) = if value.is_string() {
        (identifier(value)?, Vec::new())
    } else {
        let fields = object(value)?;
        let name = identifier(field(fields, "id")?)?;
        let properties = fields
            .get("properties")
            .and_then(Value::as_object)
            .map(|properties| {
                properties
                    .iter()
                    .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                    .collect()
            })
            .unwrap_or_default();
        (name, properties)
    };
    codecs.validate_holder(BLOCK, &name, false)?;
    let mut state = BlockState { name, properties };
    state.properties.sort_unstable();
    codecs.normalize_block_state(state)
}

fn block_state_json(state: &BlockState) -> Value {
    if state.properties.is_empty() {
        json!(state.name)
    } else {
        let properties: Fields = state
            .properties
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect();
        json!({"id": state.name, "properties": properties})
    }
}
