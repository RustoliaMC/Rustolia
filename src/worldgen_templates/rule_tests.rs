//! Block, block-state, tag, height, and composite predicates.

use std::{collections::BTreeMap, io};

use crate::{
    nbt::Tag, packs::ResourceId, phys::BlockPos, random::RandomSource, registry::RegistrySnapshot,
};

use super::codec::*;

/// Serialized form of a block state. Properties omitted by the codec are
/// filled from the registry default at resolution time.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockStateSpec {
    pub block: ResourceId,
    pub properties: BTreeMap<String, String>,
}

impl BlockStateSpec {
    pub fn default_state(block: ResourceId) -> Self {
        Self {
            block,
            properties: BTreeMap::new(),
        }
    }

    pub fn resolve(&self, registry: &RegistrySnapshot) -> Option<u32> {
        let default = registry.default_block_state(&self.block.to_string())?;
        let base = registry.block_state(default)?;
        let mut id = default;
        let mut properties: Vec<_> = base.pairs().collect();
        for index in 0..properties.len() {
            let (name, original) = properties[index];
            if let Some(value) = self.properties.get(name) {
                properties[index].1 = value;
                if let Some(updated) = registry.block_state_id(&base.name, &properties) {
                    id = updated;
                } else {
                    properties[index].1 = original;
                }
            }
        }
        Some(id)
    }

    pub fn from_runtime(registry: &RegistrySnapshot, state: u32) -> Option<Self> {
        let state = registry.block_state(state)?;
        let block = state.name.parse().ok()?;
        let default = registry.block_state(registry.default_block_state(&state.name)?)?;
        let properties = if state == default {
            BTreeMap::new()
        } else {
            state.properties.iter().cloned().collect()
        };
        Some(Self { block, properties })
    }
}

impl TemplateCodec for BlockStateSpec {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        if matches!(tag, Tag::String(_)) {
            return Ok(Self::default_state(id(tag)?));
        }
        let map = object(tag)?;
        let properties = map
            .get("properties")
            .and_then(|tag| object(tag).ok())
            .into_iter()
            .flat_map(|properties| properties.iter())
            .filter_map(|(name, value)| Some((name.to_string_lossy(), text(value).ok()?)))
            .collect();
        Ok(Self {
            block: id(field(map, "id")?)?,
            properties,
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        if self.properties.is_empty() {
            return Ok(id_tag(&self.block));
        }
        let properties = self
            .properties
            .iter()
            .map(|(key, value)| (key.as_str(), string(value)))
            .collect();
        Ok(record([
            ("id", id_tag(&self.block)),
            ("properties", Tag::Compound(properties)),
        ]))
    }
}

pub trait RuleWorld {
    fn registry(&self) -> &RegistrySnapshot;
    fn block_state(&self, pos: BlockPos) -> u32;
    fn block_in_tag(&self, block: &str, tag: &ResourceId) -> bool;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleTestType {
    AlwaysTrue,
    BlockMatch,
    BlockStateMatch,
    RandomBlockMatch,
    RandomBlockStateMatch,
    TagMatch,
    HeightMatch,
    AllOf,
    AnyOf,
    Not,
}

impl RuleTestType {
    pub const fn name(self) -> &'static str {
        match self {
            Self::AlwaysTrue => "always_true",
            Self::BlockMatch => "block_match",
            Self::BlockStateMatch => "blockstate_match",
            Self::RandomBlockMatch => "random_block_match",
            Self::RandomBlockStateMatch => "random_blockstate_match",
            Self::TagMatch => "tag_match",
            Self::HeightMatch => "height_match",
            Self::AllOf => "all_of",
            Self::AnyOf => "any_of",
            Self::Not => "not",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RuleTest {
    AlwaysTrue,
    BlockMatch {
        block: ResourceId,
    },
    BlockStateMatch {
        block_state: BlockStateSpec,
    },
    RandomBlockMatch {
        block: ResourceId,
        probability: f32,
    },
    RandomBlockStateMatch {
        block_state: BlockStateSpec,
        probability: f32,
    },
    TagMatch {
        tag: ResourceId,
    },
    HeightMatch {
        min_inclusive: i32,
        max_inclusive: i32,
    },
    AllOf(Vec<Self>),
    AnyOf(Vec<Self>),
    Not(Box<Self>),
}

impl RuleTest {
    pub const fn kind(&self) -> RuleTestType {
        match self {
            Self::AlwaysTrue => RuleTestType::AlwaysTrue,
            Self::BlockMatch { .. } => RuleTestType::BlockMatch,
            Self::BlockStateMatch { .. } => RuleTestType::BlockStateMatch,
            Self::RandomBlockMatch { .. } => RuleTestType::RandomBlockMatch,
            Self::RandomBlockStateMatch { .. } => RuleTestType::RandomBlockStateMatch,
            Self::TagMatch { .. } => RuleTestType::TagMatch,
            Self::HeightMatch { .. } => RuleTestType::HeightMatch,
            Self::AllOf(_) => RuleTestType::AllOf,
            Self::AnyOf(_) => RuleTestType::AnyOf,
            Self::Not(_) => RuleTestType::Not,
        }
    }

    pub const fn min_height(min_inclusive: i32) -> Self {
        Self::HeightMatch {
            min_inclusive,
            max_inclusive: 2031,
        }
    }

    pub const fn max_height(max_inclusive: i32) -> Self {
        Self::HeightMatch {
            min_inclusive: -2032,
            max_inclusive,
        }
    }

    pub fn either(condition: Self, if_true: Self, if_false: Self) -> Self {
        Self::AnyOf(vec![
            Self::AllOf(vec![condition.clone(), if_true]),
            Self::AllOf(vec![Self::Not(Box::new(condition)), if_false]),
        ])
    }

    pub fn test_against_world_state(
        &self,
        level: &impl RuleWorld,
        pos: BlockPos,
        random: &mut impl RandomSource,
    ) -> bool {
        matches!(self, Self::AlwaysTrue) || self.test(level, level.block_state(pos), pos, random)
    }

    pub fn test(
        &self,
        level: &impl RuleWorld,
        state: u32,
        pos: BlockPos,
        random: &mut impl RandomSource,
    ) -> bool {
        let registry = level.registry();
        let block_matches = |block: &ResourceId| {
            registry
                .block_state(state)
                .is_some_and(|s| s.name == block.to_string())
        };
        match self {
            Self::AlwaysTrue => true,
            Self::BlockMatch { block } => block_matches(block),
            Self::BlockStateMatch { block_state } => block_state.resolve(registry) == Some(state),
            Self::RandomBlockMatch { block, probability } => {
                block_matches(block) && random.next_float() < *probability
            }
            Self::RandomBlockStateMatch {
                block_state,
                probability,
            } => block_state.resolve(registry) == Some(state) && random.next_float() < *probability,
            Self::TagMatch { tag } => registry
                .block_state(state)
                .is_some_and(|s| level.block_in_tag(&s.name, tag)),
            Self::HeightMatch {
                min_inclusive,
                max_inclusive,
            } => (*min_inclusive..=*max_inclusive).contains(&pos[1]),
            Self::AllOf(rules) => rules
                .iter()
                .all(|rule| rule.test(level, state, pos, random)),
            Self::AnyOf(rules) => rules
                .iter()
                .any(|rule| rule.test(level, state, pos, random)),
            Self::Not(rule) => !rule.test(level, state, pos, random),
        }
    }
}

impl TemplateCodec for RuleTest {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let map = object(tag)?;
        let state = || BlockStateSpec::from_nbt(field(map, "block_state")?);
        let probability = || float(field(map, "probability")?);
        let rules = || list(field(map, "rules")?, Self::from_nbt);
        Ok(match vanilla_dispatch(map, "predicate_type")?.as_str() {
            "always_true" => Self::AlwaysTrue,
            "block_match" => Self::BlockMatch {
                block: id(field(map, "block")?)?,
            },
            "blockstate_match" => Self::BlockStateMatch {
                block_state: state()?,
            },
            "random_block_match" => Self::RandomBlockMatch {
                block: id(field(map, "block")?)?,
                probability: probability()?,
            },
            "random_blockstate_match" => Self::RandomBlockStateMatch {
                block_state: state()?,
                probability: probability()?,
            },
            "tag_match" => Self::TagMatch {
                tag: id(field(map, "tag")?)?,
            },
            "height_match" => Self::HeightMatch {
                min_inclusive: int(field(map, "min_inclusive")?)?,
                max_inclusive: int(field(map, "max_inclusive")?)?,
            },
            "all_of" => Self::AllOf(rules()?),
            "any_of" => Self::AnyOf(rules()?),
            "not" => Self::Not(Box::new(Self::from_nbt(field(map, "rule")?)?)),
            name => return Err(invalid(format!("unknown rule test {name}"))),
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        let mut map = tagged("predicate_type", self.kind().name());
        match self {
            Self::AlwaysTrue => {}
            Self::BlockMatch { block } | Self::RandomBlockMatch { block, .. } => {
                map.insert("block", id_tag(block));
            }
            Self::BlockStateMatch { block_state }
            | Self::RandomBlockStateMatch { block_state, .. } => {
                map.insert("block_state", block_state.to_nbt()?);
            }
            Self::TagMatch { tag } => {
                map.insert("tag", id_tag(tag));
            }
            Self::HeightMatch {
                min_inclusive,
                max_inclusive,
            } => {
                map.insert("min_inclusive", Tag::Int(*min_inclusive));
                map.insert("max_inclusive", Tag::Int(*max_inclusive));
            }
            Self::AllOf(rules) | Self::AnyOf(rules) => {
                map.insert("rules", list_tag(rules, Self::to_nbt)?);
            }
            Self::Not(rule) => {
                map.insert("rule", rule.to_nbt()?);
            }
        }
        if let Self::RandomBlockMatch { probability, .. }
        | Self::RandomBlockStateMatch { probability, .. } = self
        {
            map.insert("probability", float_tag(*probability));
        }
        Ok(Tag::Compound(map))
    }
}
