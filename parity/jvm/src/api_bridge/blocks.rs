//! Block coordinates and runtime state IDs. Selections use the server's registry
//! defaults and are checked against the same registry that encodes live chunks.

use std::{collections::BTreeMap, sync::LazyLock};

use rustolia::{
    bukkit_api_block_data::{BlockDataState, BlockSchema, Property},
    bukkit_api_blocks::block::{BlockData, BlockType},
    craftbukkit_block_data::{self as craft, CraftBlockData, PropertyKind, PropertyValue},
    paper_destroystokyo_blocks::block::{CraftBlock, CraftBlockData as PaperBlockData},
    play::PluginBlockError,
    region::ChunkPos,
    registry::{BlockState, RegistrySnapshot},
};

pub use super::world::CraftWorld;

fn block_id_or_air(
    in_height: bool,
    read: impl FnOnce() -> i32,
    air: impl FnOnce() -> Option<u32>,
) -> Option<u32> {
    if !in_height {
        return air();
    }
    match read() {
        -1 => air(),
        result => u32::try_from(result).ok(),
    }
}

static SCHEMAS: LazyLock<BTreeMap<&'static str, &'static BlockSchema>> = LazyLock::new(|| {
    craft::CLASSES
        .iter()
        .flat_map(|class| {
            // Bukkit schemas require static descriptors. Intern the generated,
            // bounded catalog once, never extending it with plugin input.
            let properties: &'static [Property] = Box::leak(
                class
                    .properties
                    .iter()
                    .map(|property| match (property.kind, property.default) {
                        (PropertyKind::Boolean, PropertyValue::Boolean(default)) => {
                            Property::boolean(property.key, default)
                        }
                        (PropertyKind::Integer { min, max }, PropertyValue::Integer(default)) => {
                            Property::integer(property.key, min, max, default)
                        }
                        (PropertyKind::Enum(values), PropertyValue::Enum(default)) => {
                            Property::enumeration(property.key, values, default)
                        }
                        _ => unreachable!("invalid generated block schema"),
                    })
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            );
            class.materials.iter().map(move |&material| {
                let schema: &'static BlockSchema = Box::leak(Box::new(BlockSchema {
                    material,
                    properties,
                }));
                (material, schema)
            })
        })
        .collect()
});

#[derive(Debug)]
pub struct BlockProjection {
    pub id: u32,
    pub data: BlockData,
    pub paper: PaperBlockData,
    pub craft: Option<CraftBlockData>,
    pub bukkit: Option<BlockDataState>,
}

pub fn describe_state(id: u32, state: &BlockState) -> Option<BlockProjection> {
    let block_type = BlockType::new(state.name.parse().ok()?);
    let properties = state.pairs().collect::<Vec<_>>();
    let encoded = state_string(&state.name, &properties);
    Some(BlockProjection {
        id,
        data: BlockData {
            block_type,
            properties: state.properties.iter().cloned().collect(),
        },
        paper: PaperBlockData {
            material: state.name.clone(),
            properties: state.properties.iter().cloned().collect(),
        },
        craft: CraftBlockData::parse(&encoded).ok(),
        bukkit: SCHEMAS
            .get(state.name.as_str())
            .and_then(|schema| BlockDataState::parse(schema, &encoded).ok()),
    })
}

fn state_string(name: &str, properties: &[(&str, &str)]) -> String {
    use std::fmt::Write;

    let mut encoded = name.to_owned();
    if !properties.is_empty() {
        let mut separator = '[';
        for (name, value) in properties {
            write!(encoded, "{separator}{name}={value}").expect("writing to String");
            separator = ',';
        }
        encoded.push(']');
    }
    encoded
}

pub fn resolve_state(registry: &RegistrySnapshot, input: &str) -> Option<u32> {
    let (material, properties) = input.split_once('[').unwrap_or((input, ""));
    let key: rustolia::paper_api_registry::Key = material.parse().ok()?;
    let material = key.to_string();
    let default_id = registry.default_block_state(&material)?;
    if !input.contains('[') {
        return Some(default_id);
    }
    let properties = properties.strip_suffix(']')?.trim();
    if properties.is_empty() {
        return Some(default_id);
    }

    let mut supplied = BTreeMap::new();
    for property in properties.split(',') {
        let (name, value) = property.split_once('=')?;
        if supplied.insert(name.trim(), value.trim()).is_some() {
            return None;
        }
    }
    let default = registry.block_state(default_id)?;
    let pairs = default
        .pairs()
        .map(|(name, value)| (name, supplied.remove(name).unwrap_or(value)))
        .collect::<Vec<_>>();
    if !supplied.is_empty() {
        return None;
    }
    registry.block_state_id(&material, &pairs)
}

pub fn resolve_live_state(input: &str) -> Option<u32> {
    resolve_state(&crate::plugins::live_access()?.registry, input)
}

/// The native read includes the current callback's proposed block state.
pub fn live_block(block: CraftBlock) -> Option<BlockProjection> {
    let live = crate::plugins::live_access()?;
    let dimension = i32::try_from(block.world).ok()?;
    let [x, y, z] = block.position;
    let world = live.dimension(dimension)?;
    let id = block_id_or_air(
        world.dimension().build_range().contains(&y),
        || crate::live::rustolia_live_world_block_get(dimension, x, y, z),
        || live.registry.default_block_state("minecraft:air"),
    )?;
    describe_state(id, live.registry.block_state(id)?)
}

pub fn set_live_block(
    dimension: i32,
    pos @ [x, _, z]: [i32; 3],
    state_id: u32,
    physics: bool,
) -> Result<bool, PluginBlockError> {
    let live = crate::plugins::live_access().ok_or(PluginBlockError::Unavailable)?;
    let world = live
        .dimension(dimension)
        .ok_or(PluginBlockError::Unavailable)?;
    if crate::live::in_event_frame() && world.scheduler().owns(ChunkPos::new(x >> 4, z >> 4)) {
        return Err(PluginBlockError::Unavailable);
    }
    if world.scheduler().owns(ChunkPos::new(x >> 4, z >> 4))
        && (!world.dimension().build_range().contains(&pos[1])
            || !world.is_chunk_loaded(x >> 4, z >> 4))
    {
        return Ok(false);
    }
    world.plugin_set_block_with_physics(pos, state_id, physics)
}

#[test]
fn missing_blocks_use_registry_air_without_hiding_owner_failures() {
    let air = || Some(7);
    for dimension in [
        rustolia::level::BuiltinDimension::Overworld,
        rustolia::level::BuiltinDimension::Nether,
        rustolia::level::BuiltinDimension::End,
    ] {
        let range = dimension.build_range();
        for y in [range.start - 1, range.end] {
            assert_eq!(
                block_id_or_air(range.contains(&y), || panic!("outside height"), air),
                Some(7)
            );
        }
        for y in [range.start, range.end - 1] {
            assert_eq!(block_id_or_air(range.contains(&y), || 42, air), Some(42));
        }
    }
    assert_eq!(block_id_or_air(true, || -1, air), Some(7));
    assert_eq!(block_id_or_air(true, || -2, air), None);
}
