//! Block states and block predicates with explicit properties and optional NBT.

use super::{Argument, Reader, Result, basic::CompoundTagArgument, resources::IdentifierArgument};
use crate::{
    components::{
        DataComponentGetter,
        predicates::{CustomDataPredicate, EmptyContext},
    },
    nbt::{Compound, Tag},
    registry::{BlockState, RegistrySnapshot},
};

const BLOCKS: &str = "minecraft:block";
const UNCLOSED: &str = "argument.block.property.unclosed";

pub struct BlockStateArgument<'a> {
    pub registry: &'a RegistrySnapshot,
}

pub struct BlockPredicateArgument<'a> {
    pub registry: &'a RegistrySnapshot,
}

pub struct BlockStateParser<'a> {
    pub registry: &'a RegistrySnapshot,
}

#[derive(Clone, Debug)]
pub struct BlockResult {
    pub state_id: u32,
    pub properties: Vec<(String, String)>,
    pub nbt: Option<Compound>,
}

#[derive(Clone, Debug)]
pub struct TagResult {
    pub id: String,
    pub members: Vec<String>,
    pub properties: Vec<(String, String)>,
    pub nbt: Option<Compound>,
}

#[derive(Clone, Debug)]
pub enum BlockTest {
    Block(BlockResult),
    Tag(TagResult),
}

#[derive(Clone, Debug)]
pub struct BlockPredicate {
    blocks: Vec<String>,
    properties: Vec<(String, String)>,
    nbt: Option<CustomDataPredicate>,
}

impl BlockPredicate {
    pub fn requires_nbt(&self) -> bool {
        self.nbt.is_some()
    }

    /// The caller supplies the block entity's full serialized metadata.
    pub fn matches(&self, state: &BlockState, block_entity: Option<&Tag>) -> bool {
        self.blocks.contains(&state.name)
            && self.properties.iter().all(|(key, value)| {
                state
                    .pairs()
                    .any(|(name, actual)| name == key && property_matches(value, actual))
            })
            && self.nbt.as_ref().is_none_or(|expected| {
                block_entity
                    .is_some_and(|data| expected.matches(&BlockEntityData(data), &EmptyContext))
            })
    }
}

struct BlockEntityData<'a>(&'a Tag);

impl DataComponentGetter for BlockEntityData<'_> {
    fn get(&self, component_type: &str) -> Option<&Tag> {
        (component_type == "minecraft:custom_data").then_some(self.0)
    }
}

impl Argument for BlockStateArgument<'_> {
    type Output = BlockResult;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<BlockResult> {
        BlockStateParser {
            registry: self.registry,
        }
        .parse_for_block(reader, true)
    }
}

impl Argument for BlockPredicateArgument<'_> {
    type Output = BlockPredicate;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<BlockPredicate> {
        let parsed = BlockStateParser {
            registry: self.registry,
        }
        .parse_for_testing(reader, true)?;
        let (blocks, properties, nbt) = match parsed {
            BlockTest::Block(block) => (
                self.registry
                    .block_state(block.state_id)
                    .map(|state| state.name.clone())
                    .into_iter()
                    .collect(),
                block.properties,
                block.nbt,
            ),
            BlockTest::Tag(tag) => (tag.members, tag.properties, tag.nbt),
        };
        Ok(BlockPredicate {
            blocks,
            properties,
            nbt: nbt.map(CustomDataPredicate),
        })
    }
}

impl BlockStateParser<'_> {
    pub fn parse_for_block(&self, reader: &mut Reader<'_>, allow_nbt: bool) -> Result<BlockResult> {
        let start = reader.offset();
        if reader.peek() == Some('#') {
            return Err(reader.error("argument.block.tag.disallowed", vec![]));
        }
        self.read_block(reader, allow_nbt)
            .inspect_err(|_| reader.reset(start))
    }

    pub fn parse_for_testing(&self, reader: &mut Reader<'_>, allow_nbt: bool) -> Result<BlockTest> {
        if reader.peek() != Some('#') {
            return self
                .parse_for_block(reader, allow_nbt)
                .map(BlockTest::Block);
        }
        let start = reader.offset();
        self.read_tag(reader, allow_nbt)
            .map(BlockTest::Tag)
            .inspect_err(|_| reader.reset(start))
    }

    fn read_block(&self, reader: &mut Reader<'_>, allow_nbt: bool) -> Result<BlockResult> {
        let start = reader.offset();
        let id = IdentifierArgument.parse(reader)?;
        let Some(default_id) = self.registry.default_block_state(&id) else {
            reader.reset(start);
            return Err(reader.error("argument.block.id.invalid", vec![id]));
        };
        let default = self
            .registry
            .block_state(default_id)
            .expect("default state ID");
        let properties = read_properties(reader, &id, Some((self.registry, default)))?;
        let pairs = default
            .pairs()
            .map(|(key, value)| {
                let value = properties
                    .iter()
                    .find(|(name, _)| name == key)
                    .map_or(value, |(_, value)| value);
                (key, value)
            })
            .collect::<Vec<_>>();
        let state_id = self
            .registry
            .block_state_id(&id, &pairs)
            .expect("valid block properties");
        let nbt = read_nbt(reader, allow_nbt)?;
        Ok(BlockResult {
            state_id,
            properties,
            nbt,
        })
    }

    fn read_tag(&self, reader: &mut Reader<'_>, allow_nbt: bool) -> Result<TagResult> {
        let start = reader.offset();
        reader.expect('#')?;
        let id = IdentifierArgument.parse(reader)?;
        let members = self
            .registry
            .tag_ids(BLOCKS, &id)
            .ok()
            .flatten()
            .ok_or_else(|| {
                reader.reset(start);
                reader.error("arguments.block.tag.unknown", vec![id.clone()])
            })?;
        let members = members
            .into_iter()
            .filter_map(|raw| self.registry.name(BLOCKS, raw).map(str::to_owned))
            .collect();
        // The upstream parser leaves its diagnostic block ID at the empty default for tags.
        let properties = read_properties(reader, "minecraft:", None)?;
        let nbt = read_nbt(reader, allow_nbt)?;
        Ok(TagResult {
            id,
            members,
            properties,
            nbt,
        })
    }

    pub fn serialize(state: &BlockState) -> String {
        if state.properties.is_empty() {
            return state.name.clone();
        }
        let pairs = state
            .pairs()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>();
        format!("{}[{}]", state.name, pairs.join(","))
    }
}

fn read_nbt(reader: &mut Reader<'_>, allowed: bool) -> Result<Option<Compound>> {
    if allowed && reader.peek() == Some('{') {
        CompoundTagArgument.parse(reader).map(Some)
    } else {
        Ok(None)
    }
}

fn property_matches(input: &str, canonical: &str) -> bool {
    input == canonical
        || canonical
            .parse::<i32>()
            .ok()
            .is_some_and(|number| input.parse() == Ok(number))
}

fn read_properties(
    reader: &mut Reader<'_>,
    id: &str,
    block: Option<(&RegistrySnapshot, &BlockState)>,
) -> Result<Vec<(String, String)>> {
    let mut properties = Vec::<(String, String)>::new();
    if !reader.eat('[') {
        return Ok(properties);
    }
    let mut value_start = None;
    reader.skip_whitespace();
    while !matches!(reader.peek(), None | Some(']')) {
        reader.skip_whitespace();
        let key_start = reader.offset();
        let key = reader.read_string()?;
        if block.is_some_and(|(_, state)| !state.pairs().any(|(name, _)| name == key)) {
            reader.reset(key_start);
            return Err(reader.error("argument.block.property.unknown", vec![id.into(), key]));
        }
        if properties.iter().any(|(name, _)| *name == key) {
            reader.reset(key_start);
            return Err(reader.error("argument.block.property.duplicate", vec![key, id.into()]));
        }
        reader.skip_whitespace();
        if !reader.eat('=') {
            if block.is_none() {
                reader.reset(key_start);
            }
            return Err(reader.error("argument.block.property.novalue", vec![key, id.into()]));
        }
        reader.skip_whitespace();
        let start = reader.offset();
        let raw = reader.read_string()?;
        let value = if let Some((registry, state)) = block {
            registry
                .block_states()
                .iter()
                .filter(|candidate| candidate.name == state.name)
                .flat_map(BlockState::pairs)
                .find(|(name, value)| *name == key && property_matches(&raw, value))
                .map(|(_, value)| value.to_owned())
                .ok_or_else(|| {
                    reader.reset(start);
                    reader.error(
                        "argument.block.property.invalid",
                        vec![id.into(), raw.clone(), key.clone()],
                    )
                })?
        } else {
            value_start = Some(start);
            raw
        };
        properties.push((key, value));
        reader.skip_whitespace();
        match reader.peek() {
            Some(',') => {
                value_start = None;
                reader.read();
            }
            Some(']') | None => break,
            _ => return Err(reader.error(UNCLOSED, vec![])),
        }
    }
    if !reader.eat(']') {
        if let Some(start) = value_start {
            reader.reset(start);
        }
        return Err(reader.error(UNCLOSED, vec![]));
    }
    Ok(properties)
}
