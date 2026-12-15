//! Structure placement processor dispatch, rule evaluation, and liquid settings.

use std::io;

use serde_json::Value;

use crate::{
    command_args::{Reader, blocks::BlockStateParser},
    nbt::{Compound, Tag},
    packs::ResourceId,
    phys::BlockPos,
    random::{LegacyRandomSource, PositionalRandomFactory, RandomSource, position_seed},
    value_providers::{IntProvider, IntProviders},
};

use super::{
    block_entity_modifiers::RuleBlockEntityModifier,
    codec::*,
    pos_tests::PosRuleTest,
    rule_tests::{BlockStateSpec, RuleTest, RuleWorld},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiquidSettings {
    IgnoreWaterlogging,
    ApplyWaterlogging,
}

impl TemplateCodec for LiquidSettings {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        match text(tag)?.as_str() {
            "ignore_waterlogging" => Ok(Self::IgnoreWaterlogging),
            "apply_waterlogging" => Ok(Self::ApplyWaterlogging),
            name => Err(invalid(format!("unknown liquid settings {name}"))),
        }
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        Ok(string(match self {
            Self::IgnoreWaterlogging => "ignore_waterlogging",
            Self::ApplyWaterlogging => "apply_waterlogging",
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessorRule {
    pub input_predicate: RuleTest,
    pub location_predicate: RuleTest,
    pub position_predicate: PosRuleTest,
    pub output_state: BlockStateSpec,
    pub block_entity_modifier: RuleBlockEntityModifier,
}

impl ProcessorRule {
    pub fn test(
        &self,
        level: &impl RuleWorld,
        input_state: u32,
        template_pos: BlockPos,
        world_pos: BlockPos,
        reference_pos: BlockPos,
        random: &mut impl RandomSource,
    ) -> bool {
        self.input_predicate
            .test(level, input_state, world_pos, random)
            && self
                .location_predicate
                .test_against_world_state(level, world_pos, random)
            && self
                .position_predicate
                .test(template_pos, world_pos, reference_pos, random)
    }

    pub fn output_tag(
        &self,
        random: &mut impl RandomSource,
        tag: Option<Compound>,
    ) -> Option<Compound> {
        self.block_entity_modifier.apply(random, tag)
    }
}

impl TemplateCodec for ProcessorRule {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let map = object(tag)?;
        Ok(Self {
            input_predicate: RuleTest::from_nbt(field(map, "input_predicate")?)?,
            location_predicate: RuleTest::from_nbt(field(map, "location_predicate")?)?,
            position_predicate: optional(map, "position_predicate", PosRuleTest::from_nbt)
                .unwrap_or_default()
                .unwrap_or_default(),
            output_state: BlockStateSpec::from_nbt(field(map, "output_state")?)?,
            block_entity_modifier: optional(
                map,
                "block_entity_modifier",
                RuleBlockEntityModifier::from_nbt,
            )
            .unwrap_or_default()
            .unwrap_or_default(),
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        let mut map: Compound = [
            ("input_predicate", self.input_predicate.to_nbt()?),
            ("location_predicate", self.location_predicate.to_nbt()?),
            ("output_state", self.output_state.to_nbt()?),
        ]
        .into_iter()
        .collect();
        if self.position_predicate != PosRuleTest::AlwaysTrue {
            map.insert("position_predicate", self.position_predicate.to_nbt()?);
        }
        if self.block_entity_modifier != RuleBlockEntityModifier::Passthrough {
            map.insert(
                "block_entity_modifier",
                self.block_entity_modifier.to_nbt()?,
            );
        }
        Ok(Tag::Compound(map))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Heightmap {
    #[default]
    WorldSurfaceWg,
    WorldSurface,
    OceanFloorWg,
    OceanFloor,
    MotionBlocking,
    MotionBlockingNoLeaves,
}

impl TemplateCodec for Heightmap {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        Ok(match text(tag)?.as_str() {
            "WORLD_SURFACE_WG" => Self::WorldSurfaceWg,
            "WORLD_SURFACE" => Self::WorldSurface,
            "OCEAN_FLOOR_WG" => Self::OceanFloorWg,
            "OCEAN_FLOOR" => Self::OceanFloor,
            "MOTION_BLOCKING" => Self::MotionBlocking,
            "MOTION_BLOCKING_NO_LEAVES" => Self::MotionBlockingNoLeaves,
            name => return Err(invalid(format!("unknown heightmap {name}"))),
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        Ok(string(match self {
            Self::WorldSurfaceWg => "WORLD_SURFACE_WG",
            Self::WorldSurface => "WORLD_SURFACE",
            Self::OceanFloorWg => "OCEAN_FLOOR_WG",
            Self::OceanFloor => "OCEAN_FLOOR",
            Self::MotionBlocking => "MOTION_BLOCKING",
            Self::MotionBlockingNoLeaves => "MOTION_BLOCKING_NO_LEAVES",
        }))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BlockSet {
    Tag(ResourceId),
    Blocks(Vec<ResourceId>),
}

impl BlockSet {
    fn contains(&self, level: &impl RuleWorld, state: u32) -> bool {
        let Some(state) = level.registry().block_state(state) else {
            return false;
        };
        match self {
            Self::Tag(tag) => level.block_in_tag(&state.name, tag),
            Self::Blocks(blocks) => blocks.iter().any(|block| state.name == block.to_string()),
        }
    }
}

impl TemplateCodec for BlockSet {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        match tag {
            Tag::String(_) => {
                let value = text(tag)?;
                if let Some(tag) = value.strip_prefix('#') {
                    Ok(Self::Tag(tag.parse()?))
                } else {
                    Ok(Self::Blocks(vec![value.parse()?]))
                }
            }
            _ => Ok(Self::Blocks(list(tag, id)?)),
        }
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        Ok(match self {
            Self::Tag(tag) => string(&format!("#{tag}")),
            Self::Blocks(blocks) => match blocks.as_slice() {
                [block] => id_tag(block),
                _ => Tag::List(blocks.iter().map(id_tag).collect()),
            },
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StructureProcessorType {
    BlackstoneReplace,
    BlockAge,
    BlockIgnore,
    BlockRot,
    Capped,
    Gravity,
    JigsawReplacement,
    LavaSubmergedBlock,
    Nop,
    ProtectedBlocks,
    Rule,
}

impl StructureProcessorType {
    pub const fn name(self) -> &'static str {
        match self {
            Self::BlackstoneReplace => "blackstone_replace",
            Self::BlockAge => "block_age",
            Self::BlockIgnore => "block_ignore",
            Self::BlockRot => "block_rot",
            Self::Capped => "capped",
            Self::Gravity => "gravity",
            Self::JigsawReplacement => "jigsaw_replacement",
            Self::LavaSubmergedBlock => "lava_submerged_block",
            Self::Nop => "nop",
            Self::ProtectedBlocks => "protected_blocks",
            Self::Rule => "rule",
        }
    }
}

pub struct StructureProcessorTypes;

impl StructureProcessorTypes {
    pub const ALL: [StructureProcessorType; 11] = {
        use StructureProcessorType::*;
        [
            BlackstoneReplace,
            BlockAge,
            BlockIgnore,
            BlockRot,
            Capped,
            Gravity,
            JigsawReplacement,
            LavaSubmergedBlock,
            Nop,
            ProtectedBlocks,
            Rule,
        ]
    };
}

#[derive(Clone, Debug, PartialEq)]
pub enum StructureProcessor {
    BlockIgnore {
        blocks: Vec<ResourceId>,
    },
    Gravity {
        heightmap: Heightmap,
        offset: i32,
    },
    JigsawReplacement,
    Nop,
    Rule {
        rules: Vec<ProcessorRule>,
    },
    BlockRot {
        rottable_blocks: Option<BlockSet>,
        integrity: f32,
    },
    ProtectedBlocks {
        value: BlockSet,
    },
    Capped {
        delegate: Box<Self>,
        limit: IntProvider,
    },
    BlackstoneReplace,
    BlockAge {
        mossiness: f32,
    },
    LavaSubmergedBlock,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StructureBlockInfo {
    pub pos: BlockPos,
    pub state: u32,
    pub nbt: Option<Compound>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ProcessorPlacement {
    pub target_pos: BlockPos,
    pub reference_pos: BlockPos,
    pub debug_keep_jigsaws: bool,
}

pub trait ProcessorWorld: RuleWorld {
    fn height(&self, heightmap: Heightmap, x: i32, z: i32) -> i32;
    fn is_server_level(&self) -> bool;
    fn world_seed(&self) -> i64;

    /// Override when structure settings carry a shared random stream.
    fn placement_float(&mut self, pos: BlockPos) -> f32 {
        let [x, y, z] = pos;
        LegacyRandomSource::new(position_seed(x, y, z)).next_float()
    }

    /// Dispatch processors whose placement logic belongs to another terrain module.
    fn process_terrain(
        &mut self,
        processor: &StructureProcessor,
        placement: ProcessorPlacement,
        template_pos: BlockPos,
        block: StructureBlockInfo,
    ) -> io::Result<Option<StructureBlockInfo>>;
}

impl StructureProcessor {
    pub const fn kind(&self) -> StructureProcessorType {
        match self {
            Self::BlackstoneReplace => StructureProcessorType::BlackstoneReplace,
            Self::BlockAge { .. } => StructureProcessorType::BlockAge,
            Self::BlockIgnore { .. } => StructureProcessorType::BlockIgnore,
            Self::BlockRot { .. } => StructureProcessorType::BlockRot,
            Self::Capped { .. } => StructureProcessorType::Capped,
            Self::Gravity { .. } => StructureProcessorType::Gravity,
            Self::JigsawReplacement => StructureProcessorType::JigsawReplacement,
            Self::LavaSubmergedBlock => StructureProcessorType::LavaSubmergedBlock,
            Self::Nop => StructureProcessorType::Nop,
            Self::ProtectedBlocks { .. } => StructureProcessorType::ProtectedBlocks,
            Self::Rule { .. } => StructureProcessorType::Rule,
        }
    }

    pub fn process_block(
        &self,
        level: &mut impl ProcessorWorld,
        placement: ProcessorPlacement,
        template_pos: BlockPos,
        mut block: StructureBlockInfo,
    ) -> io::Result<Option<StructureBlockInfo>> {
        match self {
            Self::BlockIgnore { blocks } => {
                if level
                    .registry()
                    .block_state(block.state)
                    .is_some_and(|state| blocks.iter().any(|id| id.to_string() == state.name))
                {
                    return Ok(None);
                }
            }
            Self::Gravity { heightmap, offset } => {
                let heightmap = match (heightmap, level.is_server_level()) {
                    (Heightmap::WorldSurfaceWg, true) => Heightmap::WorldSurface,
                    (Heightmap::OceanFloorWg, true) => Heightmap::OceanFloor,
                    _ => *heightmap,
                };
                let [x, _, z] = block.pos;
                block.pos[1] = level
                    .height(heightmap, x, z)
                    .wrapping_add(*offset)
                    .wrapping_add(template_pos[1]);
            }
            Self::JigsawReplacement => {
                let registry = level.registry();
                if !placement.debug_keep_jigsaws
                    && registry
                        .block_state(block.state)
                        .is_some_and(|s| s.name == "minecraft:jigsaw")
                    && let Some(nbt) = &block.nbt
                {
                    let state = nbt
                        .get("final_state")
                        .and_then(|tag| text(tag).ok())
                        .unwrap_or_else(|| "minecraft:air".into());
                    let parser = BlockStateParser { registry };
                    let Ok(result) = parser.parse_for_block(&mut Reader::new(&state), true) else {
                        return Ok(None);
                    };
                    if registry
                        .block_state(result.state_id)
                        .is_some_and(|s| s.name == "minecraft:structure_void")
                    {
                        return Ok(None);
                    }
                    block.state = result.state_id;
                    block.nbt = None;
                }
            }
            Self::Rule { rules } => {
                let [x, y, z] = block.pos;
                let mut random = LegacyRandomSource::new(position_seed(x, y, z));
                for rule in rules {
                    if rule.test(
                        level,
                        block.state,
                        template_pos,
                        block.pos,
                        placement.reference_pos,
                        &mut random,
                    ) {
                        block.state =
                            rule.output_state.resolve(level.registry()).ok_or_else(|| {
                                invalid(format!("unknown output block {}", rule.output_state.block))
                            })?;
                        block.nbt = rule.output_tag(&mut random, block.nbt);
                        break;
                    }
                }
            }
            Self::BlockRot {
                rottable_blocks,
                integrity,
            } => {
                if rottable_blocks
                    .as_ref()
                    .is_none_or(|blocks| blocks.contains(level, block.state))
                    && level
                        .placement_float(block.pos)
                        .partial_cmp(integrity)
                        .is_none_or(|order| order.is_gt())
                {
                    return Ok(None);
                }
            }
            Self::ProtectedBlocks { value } => {
                if value.contains(level, level.block_state(block.pos)) {
                    return Ok(None);
                }
            }
            Self::BlackstoneReplace | Self::BlockAge { .. } | Self::LavaSubmergedBlock => {
                return level.process_terrain(self, placement, template_pos, block);
            }
            Self::Nop | Self::Capped { .. } => {}
        }
        Ok(Some(block))
    }

    pub fn evaluates_entire_piece_state(&self) -> bool {
        matches!(self, Self::Capped { .. })
    }

    pub fn finalize_processing(
        &self,
        level: &mut impl ProcessorWorld,
        placement: ProcessorPlacement,
        original: &[StructureBlockInfo],
        mut processed: Vec<StructureBlockInfo>,
    ) -> io::Result<Vec<StructureBlockInfo>> {
        let Self::Capped { delegate, limit } = self else {
            return Ok(processed);
        };
        if original.len() != processed.len() || processed.is_empty() {
            return Ok(processed);
        }
        let count =
            i32::try_from(processed.len()).map_err(|_| invalid("too many blocks in a template"))?;
        let [x, y, z] = placement.target_pos;
        let mut random = LegacyRandomSource::new(level.world_seed())
            .fork_positional()
            .at(x, y, z);
        let max = limit.sample(&mut random).min(count);
        if max < 1 {
            return Ok(processed);
        }
        let mut indices: Vec<_> = (0..processed.len()).collect();
        for end in (2..=count).rev() {
            indices.swap(end as usize - 1, random.next_bounded(end) as usize);
        }
        let mut replaced = 0;
        for index in indices {
            let current = &mut processed[index];
            if let Some(updated) =
                delegate.process_block(level, placement, original[index].pos, current.clone())?
                && updated != *current
            {
                *current = updated;
                replaced += 1;
                if replaced == max {
                    break;
                }
            }
        }
        Ok(processed)
    }
}

fn integrity(tag: &Tag) -> io::Result<f32> {
    let value = float(tag)?;
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        Err(invalid("block rot integrity must lie within [0, 1]"))
    }
}

// IntProviders exposes its codec through JSON. Retain the numeric tag types
// of the provider fields when embedding that codec in a processor's NBT.
fn provider_tag(value: &Value) -> Tag {
    match value {
        Value::Number(n) => match n.as_i64() {
            Some(n) => Tag::Int(n as i32),
            None => float_tag(n.as_f64().unwrap_or(f64::NAN) as f32),
        },
        Value::Object(map) => Tag::Compound(
            map.iter()
                .map(|(key, value)| (key.as_str(), provider_tag(value)))
                .collect(),
        ),
        Value::Array(list) => Tag::List(list.iter().map(provider_tag).collect()),
        _ => json_to_nbt(value),
    }
}

impl TemplateCodec for StructureProcessor {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let map = object(tag)?;
        Ok(match vanilla_dispatch(map, "processor_type")?.as_str() {
            "block_ignore" => Self::BlockIgnore {
                blocks: list(field(map, "blocks")?, |tag| {
                    Ok(BlockStateSpec::from_nbt(tag)?.block)
                })?,
            },
            "gravity" => Self::Gravity {
                heightmap: optional(map, "heightmap", Heightmap::from_nbt)?.unwrap_or_default(),
                offset: optional(map, "offset", int)?.unwrap_or_default(),
            },
            "jigsaw_replacement" => Self::JigsawReplacement,
            "nop" => Self::Nop,
            "rule" => Self::Rule {
                rules: list(field(map, "rules")?, ProcessorRule::from_nbt)?,
            },
            "block_rot" => Self::BlockRot {
                rottable_blocks: optional(map, "rottable_blocks", BlockSet::from_nbt)?,
                integrity: integrity(field(map, "integrity")?)?,
            },
            "protected_blocks" => Self::ProtectedBlocks {
                value: BlockSet::from_nbt(field(map, "value")?)?,
            },
            "capped" => Self::Capped {
                delegate: Box::new(Self::from_nbt(field(map, "delegate")?)?),
                limit: IntProviders::from_json_positive(&nbt_to_json(field(map, "limit")?)?)?,
            },
            "blackstone_replace" => Self::BlackstoneReplace,
            "block_age" => Self::BlockAge {
                mossiness: float(field(map, "mossiness")?)?,
            },
            "lava_submerged_block" => Self::LavaSubmergedBlock,
            name => return Err(invalid(format!("unknown structure processor {name}"))),
        })
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        let mut map = tagged("processor_type", self.kind().name());
        match self {
            Self::BlockIgnore { blocks } => {
                map.insert("blocks", Tag::List(blocks.iter().map(id_tag).collect()));
            }
            Self::Gravity { heightmap, offset } => {
                if *heightmap != Heightmap::default() {
                    map.insert("heightmap", heightmap.to_nbt()?);
                }
                if *offset != 0 {
                    map.insert("offset", Tag::Int(*offset));
                }
            }
            Self::Rule { rules } => {
                map.insert("rules", list_tag(rules, ProcessorRule::to_nbt)?);
            }
            Self::BlockRot {
                rottable_blocks,
                integrity: value,
            } => {
                if let Some(blocks) = rottable_blocks {
                    map.insert("rottable_blocks", blocks.to_nbt()?);
                }
                let tag = float_tag(*value);
                integrity(&tag)?;
                map.insert("integrity", tag);
            }
            Self::ProtectedBlocks { value } => {
                map.insert("value", value.to_nbt()?);
            }
            Self::Capped { delegate, limit } => {
                IntProviders::validate(1, i32::MAX, limit)?;
                map.insert("delegate", delegate.to_nbt()?);
                map.insert("limit", provider_tag(&IntProviders::to_json(limit)));
            }
            Self::BlockAge { mossiness } => {
                map.insert("mossiness", float_tag(*mossiness));
            }
            Self::BlackstoneReplace
            | Self::LavaSubmergedBlock
            | Self::JigsawReplacement
            | Self::Nop => {}
        }
        Ok(Tag::Compound(map))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StructureProcessorList(pub Vec<StructureProcessor>);

impl StructureProcessorList {
    pub fn process_block(
        &self,
        level: &mut impl ProcessorWorld,
        placement: ProcessorPlacement,
        template_pos: BlockPos,
        mut block: StructureBlockInfo,
    ) -> io::Result<Option<StructureBlockInfo>> {
        for processor in &self.0 {
            let Some(processed) = processor.process_block(level, placement, template_pos, block)?
            else {
                return Ok(None);
            };
            block = processed;
        }
        Ok(Some(block))
    }

    pub fn finalize_processing(
        &self,
        level: &mut impl ProcessorWorld,
        placement: ProcessorPlacement,
        original: &[StructureBlockInfo],
        mut processed: Vec<StructureBlockInfo>,
    ) -> io::Result<Vec<StructureBlockInfo>> {
        for processor in &self.0 {
            processed = processor.finalize_processing(level, placement, original, processed)?;
        }
        Ok(processed)
    }
}

impl TemplateCodec for StructureProcessorList {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        let values = match tag {
            Tag::Compound(map) => field(map, "processors")?,
            _ => tag,
        };
        Ok(Self(list(values, StructureProcessor::from_nbt)?))
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        Ok(record([(
            "processors",
            list_tag(&self.0, StructureProcessor::to_nbt)?,
        )]))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProcessorListHolder {
    Reference(ResourceId),
    Direct(StructureProcessorList),
}

impl TemplateCodec for ProcessorListHolder {
    fn from_nbt(tag: &Tag) -> io::Result<Self> {
        if matches!(tag, Tag::String(_)) {
            Ok(Self::Reference(id(tag)?))
        } else {
            Ok(Self::Direct(StructureProcessorList::from_nbt(tag)?))
        }
    }

    fn to_nbt(&self) -> io::Result<Tag> {
        match self {
            Self::Reference(value) => Ok(id_tag(value)),
            Self::Direct(value) => value.to_nbt(),
        }
    }
}
