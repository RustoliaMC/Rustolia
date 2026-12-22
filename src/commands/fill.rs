//! FillCommand with block-state and block-tag predicates. A predicate
//! restricts only explicitly supplied properties, never the full default state.
mod clone;
use super::{
    BlockState, COORDINATES, CommandError, CoordinateSource, RegistrySnapshot, UNKNOWN, block,
};
pub use clone::{CloneBlocks, CloneMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillMode {
    Replace,
    Keep,
    Destroy,
    Outline,
    Hollow,
    Strict,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fill<P = [i32; 3]> {
    pub from: P,
    pub to: P,
    pub state: BlockState,
    pub mode: FillMode,
    pub(crate) data: Option<Box<crate::nbt::Compound>>,
    filter: Option<Predicate>,
}

#[derive(Clone, Debug, PartialEq)]
struct Predicate {
    blocks: Vec<u32>,
    properties: Vec<(String, String)>,
}

impl Fill {
    pub(crate) fn matches(&self, registry: &RegistrySnapshot, id: u32) -> bool {
        self.filter
            .as_ref()
            .is_none_or(|predicate| predicate.matches(registry, id))
    }
}

impl Predicate {
    fn matches(&self, registry: &RegistrySnapshot, id: u32) -> bool {
        let Some(state) = registry.block_state(id) else {
            return false;
        };
        registry
            .id("minecraft:block", &state.name)
            .is_some_and(|block| self.blocks.binary_search(&block).is_ok())
            && self.properties.iter().all(|(key, value)| {
                state
                    .pairs()
                    .any(|(k, v)| k == key.as_str() && v == value.as_str())
            })
    }
}

fn predicate(input: &str, registry: &RegistrySnapshot) -> Result<Predicate, CommandError> {
    let (name, raw) = match input.split_once('[') {
        None => (input, ""),
        Some((name, rest)) => (
            name,
            rest.strip_suffix(']')
                .ok_or(CommandError("Expected closing ]"))?,
        ),
    };
    let mut blocks = if let Some(tag) = name.strip_prefix('#') {
        registry
            .tag_ids("minecraft:block", &block::qualified(tag))
            .ok()
            .flatten()
            .ok_or(CommandError("Unknown block tag"))?
    } else {
        block::parse(input, registry)?;
        vec![
            registry
                .id("minecraft:block", &block::qualified(name))
                .ok_or(CommandError("Unknown block"))?,
        ]
    };
    blocks.sort_unstable();
    let mut properties: Vec<(String, String)> = Vec::new();
    for property in raw.trim().split_terminator(',') {
        let (key, value) = property
            .split_once('=')
            .ok_or(CommandError("Expected property=value"))?;
        let key = block::unquote(key);
        let value = block::unquote(value);
        if key.is_empty() || value.is_empty() || properties.iter().any(|(name, _)| name == key) {
            return Err(CommandError("Invalid block property"));
        }
        properties.push((key.to_owned(), value.to_owned()));
    }
    Ok(Predicate { blocks, properties })
}

/// Retain offsets until execute has redirected the source position and
/// scaled it for the destination dimension. Floor only the final values.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockPosition(crate::command_args::coordinates::Coordinates);

impl BlockPosition {
    pub(super) fn parse(input: &str) -> Result<(Self, &str), CommandError> {
        use crate::command_args::{Argument, Reader, coordinates::BlockPosArgument};
        let mut reader = Reader::new(input);
        let pos = BlockPosArgument
            .parse(&mut reader)
            .map_err(|_| COORDINATES)?;
        let tail = reader.remaining();
        if !tail.is_empty() && !tail.starts_with(' ') {
            return Err(COORDINATES);
        }
        Ok((Self(pos), tail.trim_start_matches(' ')))
    }

    pub(crate) fn resolve(
        self,
        origin: impl Into<CoordinateSource>,
    ) -> Result<[i32; 3], CommandError> {
        let point = self.0.position(origin.into()).map(f64::floor);
        if point
            .iter()
            .any(|&value| !(i32::MIN as f64..=i32::MAX as f64).contains(&value))
        {
            return Err(COORDINATES);
        }
        Ok(point.map(|v| v as i32))
    }
}

impl Fill<BlockPosition> {
    pub(crate) fn resolve(
        self,
        origin: impl Into<CoordinateSource> + Copy,
    ) -> Result<Fill, CommandError> {
        Ok(Fill {
            from: self.from.resolve(origin)?,
            to: self.to.resolve(origin)?,
            state: self.state,
            mode: self.mode,
            data: self.data,
            filter: self.filter,
        })
    }
}

// Brackets can contain spaces between properties.
pub(super) fn split_state(input: &str) -> Option<(&str, &str)> {
    let (head, tail) = input.split_once(' ')?;
    if head.contains('[') && !head.contains(']') {
        let end = input.find("] ")? + 1;
        Some((&input[..end], &input[end + 1..]))
    } else {
        Some((head, tail))
    }
}

pub(super) fn parse(
    args: &str,
    registry: &RegistrySnapshot,
) -> Result<Fill<BlockPosition>, CommandError> {
    let (from, tail) = BlockPosition::parse(args)?;
    let (to, tail) = BlockPosition::parse(tail)?;
    let (state, data, tail) = block::input(tail)?;
    let state = block::parse(state, registry)?;
    let (filter, mode) = if let Some(rest) = tail.strip_prefix("replace ") {
        let (filter, mode) = split_state(rest).unwrap_or((rest, ""));
        (Some(predicate(filter, registry)?), mode)
    } else {
        (None, tail)
    };
    let mode = match mode {
        "" => FillMode::Replace,
        "replace" if filter.is_none() => FillMode::Replace,
        "keep" if filter.is_none() => FillMode::Keep,
        "destroy" => FillMode::Destroy,
        "outline" => FillMode::Outline,
        "hollow" => FillMode::Hollow,
        "strict" => FillMode::Strict,
        _ => return Err(UNKNOWN),
    };
    Ok(Fill {
        from,
        to,
        state,
        mode,
        data: data.map(Box::new),
        filter,
    })
}

#[test]
fn fill_reads_block_entity_data_before_the_mode() {
    let registry = crate::registry::terrain_registry(&["minecraft:chest"]);
    let fill = parse(
        r#"0 64 0 1 64 0 chest{CustomName:"Supply Chest"} strict"#,
        &registry,
    )
    .unwrap()
    .resolve([0.; 3])
    .unwrap();
    assert_eq!(fill.mode, FillMode::Strict);
    assert_eq!(
        fill.data.unwrap().get("CustomName"),
        Some(&crate::nbt::Tag::String("Supply Chest".into()))
    );
}

#[test]
fn fill_destroy_parses_and_is_advertised() {
    let registry = crate::registry::terrain_registry(&["minecraft:stone"]);
    let fill = parse("0 64 0 1 64 0 air destroy", &registry).unwrap();
    assert_eq!(fill.mode, FillMode::Destroy);
    let tree = super::CommandSet::only(&[super::CommandKind::Fill]).tree();
    assert!(tree.windows(7).any(|bytes| bytes == b"destroy"));
}
