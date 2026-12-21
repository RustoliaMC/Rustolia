//! Generation and simulation operations over native chunk data.
#![forbid(unsafe_code)]

use crate::blocks_extra::{interactive::RedStoneOreBlock, offset};
use crate::chunk::{BlockState, ChunkData};
use crate::chunk_wire::ChunkIds;
use crate::data_core::{CachedOutput, DataProvider, PackOutput, save_json};
use crate::gametest::{GameTestBlock, StructureUtils, TestTemplate};
use crate::nbt::{Compound, Tag};
use crate::phys::{BlockPos, Direction};
use crate::protocol::invalid;
use crate::registry::RegistrySnapshot;
use crate::world_level_core::ChunkPos;
use crate::world_misc_core::ticks::{SavedTick, ScheduledTick, TickPriority};
use crate::world_subsystems::{
    lighting::{DataLayer, LightLayer},
    pathfinder::{
        MobPathTypes, PathComputationType, PathFluid, PathNode, PathType, PathfindingWorld,
        SwimNodeEvaluator,
    },
    redstone::{
        DefaultRedstoneWireEvaluator, ExperimentalRedstoneWireEvaluator, Orientation,
        RedstoneWireEvaluator, SideBias, WireWorld,
    },
};
use crate::worldgen_core::heightmap::{Heightmap, HeightmapType};
use crate::worldgen_templates::loader::LoadedStructureTemplate;
use crate::worldgen_templates::{TemplateCodec, rule_tests::BlockStateSpec};
use std::io;

pub(super) fn chunk_at(pos: BlockPos) -> crate::region::ChunkPos {
    let ChunkPos { x, z } = ChunkPos::containing(pos);
    crate::region::ChunkPos::new(x, z)
}

fn contains(chunk: &ChunkData, pos: BlockPos) -> bool {
    chunk_at(pos) == chunk.pos()
}

fn chunk_state(state: &crate::registry::BlockState) -> BlockState {
    state.pairs().fold(
        BlockState::new(state.name.as_str()),
        |block, (name, value)| block.with_property(name, value),
    )
}

fn decode_block_template(
    template: &Compound,
    registry: &RegistrySnapshot,
    palette_index: usize,
) -> io::Result<LoadedStructureTemplate> {
    let palette = match template.get("palettes") {
        Some(Tag::List(palettes)) => palettes.get(palette_index),
        None if palette_index == 0 => template.get("palette"),
        _ => None,
    };
    let Some(Tag::List(palette)) = palette else {
        return Err(invalid("missing template palette"));
    };
    if !matches!(template.get("entities"), None | Some(Tag::List(_)))
        || matches!(template.get("entities"), Some(Tag::List(entities)) if !entities.is_empty())
    {
        return Err(invalid("expected a block-only template"));
    }
    let Some(Tag::List(blocks)) = template.get("blocks") else {
        return Err(invalid("missing template blocks"));
    };
    for block in blocks {
        let Tag::Compound(block) = block else {
            return Err(invalid("invalid template block entry"));
        };
        let Some(Tag::List(pos)) = block.get("pos") else {
            return Err(invalid("invalid template block position"));
        };
        if !matches!(pos.as_slice(), [Tag::Int(_), Tag::Int(_), Tag::Int(_)])
            || !matches!(block.get("state"), Some(Tag::Int(id)) if (0..palette.len()).contains(&(*id as usize)))
            || block.get("nbt").is_some()
        {
            return Err(invalid("invalid block-only template entry"));
        }
    }
    let mut canonical = Vec::with_capacity(palette.len());
    for entry in palette {
        let block = match entry {
            Tag::Compound(fields) => {
                BlockState::from_nbt(fields.clone()).map_err(io::Error::other)?
            }
            Tag::String(id) => BlockState::new(id.clone()),
            _ => return Err(invalid("invalid template palette entry")),
        };
        let id = registry
            .block_id(&block)
            .ok_or_else(|| invalid("unknown template palette state"))?;
        let state = BlockStateSpec::from_runtime(registry, id)
            .ok_or_else(|| invalid("unknown template palette state"))?;
        canonical.push(match state.to_nbt()? {
            Tag::String(id) => Tag::Compound([("id", Tag::String(id))].into_iter().collect()),
            compound => compound,
        });
    }
    let mut normalized = template.clone();
    normalized.remove("palettes");
    normalized.insert("palette", Tag::List(canonical));
    LoadedStructureTemplate::read(&normalized, registry)
}

impl ChunkData {
    /// Resolve an actual chunk column's world-surface heightmap over the
    /// supplied build height, including absent all-air sections.
    pub fn world_surface(&self, section_count: u16) -> io::Result<Heightmap> {
        let height = i32::from(section_count) * 16;
        let min_y = self.min_section_y() * 16;
        if height == 0
            || min_y + height > 2048
            || !ChunkPos::new(self.pos().x, self.pos().z).is_valid()
        {
            return Err(invalid("invalid heightmap build height"));
        }
        let origin = ChunkPos::new(self.pos().x, self.pos().z).world_position();
        let mut map = Heightmap::new(HeightmapType::WorldSurface, min_y, height);
        map.prime(min_y + height - 16, |_, [x, y, z]| {
            self.block(origin[0] + x, y, origin[2] + z)
                .is_some_and(|block| !is_air(block))
        });
        Ok(map)
    }

    /// Place one palette of a block-only NBT template inside this column.
    /// All writes succeed together, including when a destination section is missing.
    pub fn place_block_template(
        &mut self,
        registry: &RegistrySnapshot,
        template: &Compound,
        origin: BlockPos,
        palette: usize,
    ) -> io::Result<()> {
        let template = decode_block_template(template, registry, palette)?;
        let blocks = &template.palettes[0];
        if template.size.into_iter().any(|size| size <= 0) {
            return Err(invalid(
                "expected a block-only template with positive dimensions",
            ));
        }
        let mut staged = self.clone();
        for block in blocks {
            if registry
                .block_metadata(block.state)
                .is_some_and(|state| state.has_block_entity)
                || (0..3).any(|axis| !(0..template.size[axis]).contains(&block.pos[axis]))
            {
                return Err(invalid("invalid block-only template entry"));
            }
            let [x, y, z] = offset(origin, block.pos)
                .filter(|&pos| contains(self, pos))
                .ok_or_else(|| invalid("template extends outside chunk"))?;
            let state = registry
                .block_state(block.state)
                .ok_or_else(|| invalid("unknown template block state"))?;
            if state.name != "minecraft:structure_void" {
                if self
                    .block(x, y, z)
                    .and_then(|old| registry.block_id(old))
                    .and_then(|id| registry.block_metadata(id))
                    .is_some_and(|old| old.has_block_entity)
                {
                    return Err(invalid("template would overwrite a block entity"));
                }
                staged
                    .set_block(x, y, z, chunk_state(state))
                    .map_err(io::Error::other)?;
            }
        }
        *self = staged;
        Ok(())
    }

    /// Capture a bounded block-state fixture for a GameTest structure.
    pub fn game_test_template(&self, origin: BlockPos, size: BlockPos) -> io::Result<TestTemplate> {
        if size.into_iter().any(|axis| !(1..=16).contains(&axis)) {
            return Err(invalid("GameTest fixture dimensions must be in 1..=16"));
        }
        let mut blocks = std::collections::BTreeMap::new();
        for local in StructureUtils::blocks_between([0; 3], size.map(|axis| axis - 1)) {
            let [x, y, z] =
                offset(origin, local).ok_or_else(|| invalid("GameTest position overflow"))?;
            let state = self
                .block(x, y, z)
                .ok_or_else(|| invalid("GameTest fixture contains an unavailable block"))?;
            let mut block = GameTestBlock::new(state.name().to_string_lossy().parse()?);
            if let Some(properties) = state.properties() {
                for (name, value) in properties.iter() {
                    let Tag::String(value) = value else {
                        return Err(invalid("invalid GameTest block property"));
                    };
                    block
                        .properties
                        .insert(name.to_string_lossy(), value.to_string_lossy());
                }
            }
            blocks.insert(local, block);
        }
        Ok(TestTemplate { size, blocks })
    }

    /// Read a complete stored light layer independently of the other channel.
    pub fn simulation_light_layer(&self, section_y: i32, layer: LightLayer) -> Option<DataLayer> {
        let section = self.section(section_y)?;
        let bytes = match layer {
            LightLayer::Block => section.block_light_bytes(),
            LightLayer::Sky => section.sky_light_bytes(),
        }?;
        Some(DataLayer::Packed(Box::new(bytes.try_into().ok()?)))
    }

    /// Evaluate the next swim nodes against this loaded chunk. Unavailable
    /// neighboring columns are treated as blocked by the evaluator.
    pub fn swim_neighbors(
        &self,
        pos: BlockPos,
        mob: &MobPathTypes,
        allow_breaching: bool,
    ) -> Vec<PathNode> {
        if mob.size.into_iter().any(|size| !(1..=16).contains(&size))
            || !contains(self, pos)
            || self.block(pos[0], pos[1], pos[2]).is_none()
        {
            return Vec::new();
        }
        SwimNodeEvaluator::new(allow_breaching).neighbors(&ChunkPathWorld(self), mob, pos)
    }

    /// Resolve persisted tick delays against the caller's game time.
    pub fn scheduled_block_ticks(&self, game_time: i64) -> io::Result<Vec<ScheduledTick<String>>> {
        self.block_ticks()
            .map_err(io::Error::other)?
            .iter()
            .enumerate()
            .map(|(order, tick)| {
                let Tag::Compound(tick) = tick else {
                    return Err(invalid("invalid saved block tick"));
                };
                let Some(Tag::String(kind)) = tick.get("i") else {
                    return Err(invalid("missing saved block tick ID"));
                };
                let integer = |key| match tick.get(key) {
                    Some(Tag::Int(value)) => Ok(*value),
                    _ => Err(invalid("invalid saved block tick field")),
                };
                let pos = [integer("x")?, integer("y")?, integer("z")?];
                if !contains(self, pos) {
                    return Err(invalid("saved block tick extends outside chunk"));
                }
                Ok(SavedTick {
                    kind: kind.to_string_lossy(),
                    pos,
                    delay: integer("t")?,
                    priority: TickPriority::by_value(integer("p")?),
                }
                .unpack(game_time, order as i64))
            })
            .collect()
    }

    /// Apply the server-side step-on transition to stored redstone ore.
    /// The physical and block-change permissions come from the world owner.
    pub fn step_on_redstone_ore(
        &mut self,
        [x, y, z]: BlockPos,
        careful: bool,
        permit_physical: impl FnOnce() -> bool,
        permit_change: impl FnOnce() -> bool,
    ) -> io::Result<bool> {
        let Some(state) = self.block(x, y, z) else {
            return Ok(false);
        };
        if *state.name() != "minecraft:redstone_ore"
            && *state.name() != "minecraft:deepslate_redstone_ore"
        {
            return Ok(false);
        }
        let ore = RedStoneOreBlock {
            lit: state.property("lit").is_some_and(|value| *value == "true"),
        };
        let (next, _) = ore.step_on(careful, permit_physical, permit_change);
        if next != ore {
            let state = state.clone().with_property("lit", "true");
            self.set_block(x, y, z, state).map_err(io::Error::other)?;
        }
        Ok(next != ore)
    }

    /// Recompute one dust block using the supplied signal from non-dust
    /// sources. Returns the neighbor notifications for the world owner to queue.
    pub fn update_wire_power(
        &mut self,
        registry: &RegistrySnapshot,
        pos: BlockPos,
        direct_signal: u8,
        redstone_change: impl FnMut(u8, u8) -> u8,
    ) -> io::Result<Vec<BlockPos>> {
        self.update_wire_network(registry, pos, false, |_| direct_signal, redstone_change)
    }

    /// Experimental updates visit the whole connected network in this chunk.
    /// Supply non-dust input separately at each position so a remote source
    /// survives the turn-off pass.
    pub fn update_wire_network(
        &mut self,
        registry: &RegistrySnapshot,
        pos: BlockPos,
        redstone_experiments: bool,
        direct_signal: impl Fn(BlockPos) -> u8,
        redstone_change: impl FnMut(u8, u8) -> u8,
    ) -> io::Result<Vec<BlockPos>> {
        let mut world = WireUpdate {
            chunk: self,
            registry,
            direct_signal: &direct_signal,
            redstone_change,
            updates: Vec::new(),
            notifications: Vec::new(),
        };
        let orientation = Orientation::of(Direction::Up, Direction::North, SideBias::Left)
            .expect("perpendicular directions");
        if redstone_experiments {
            ExperimentalRedstoneWireEvaluator::default().update_power(
                &mut world,
                pos,
                orientation,
                false,
            );
        } else {
            DefaultRedstoneWireEvaluator.update_power(&mut world, pos, orientation, false);
        }
        let WireUpdate {
            updates,
            notifications,
            ..
        } = world;
        for (pos, power) in updates {
            let [x, y, z] = pos;
            let state = self
                .block(x, y, z)
                .and_then(|state| registry.block_id(state))
                .and_then(|id| registry.block_state(id))
                .ok_or_else(|| invalid("unknown redstone wire state"))?;
            let state = chunk_state(state).with_property("power", power.to_string());
            if registry.block_id(&state).is_none() {
                return Err(invalid("unknown updated redstone wire state"));
            }
            self.set_block(x, y, z, state).map_err(io::Error::other)?;
        }
        Ok(notifications)
    }
}

fn is_air(block: &BlockState) -> bool {
    ["minecraft:air", "minecraft:cave_air", "minecraft:void_air"]
        .into_iter()
        .any(|name| *block.name() == name)
}

struct ChunkPathWorld<'a>(&'a ChunkData);

impl ChunkPathWorld<'_> {
    fn block(&self, [x, y, z]: BlockPos) -> Option<&BlockState> {
        self.0.block(x, y, z)
    }
}

impl PathfindingWorld for ChunkPathWorld<'_> {
    fn path_type_from_loaded_state(&self, pos: BlockPos) -> Option<PathType> {
        let state = self.block(pos)?;
        Some(if is_air(state) {
            PathType::Open
        } else if self.is_water_block(pos) {
            PathType::Water
        } else if *state.name() == "minecraft:lava" {
            PathType::Lava
        } else {
            PathType::Blocked
        })
    }

    fn fluid(&self, pos: BlockPos) -> PathFluid {
        if self.is_water_block(pos)
            || self
                .block(pos)
                .and_then(|block| block.property("waterlogged"))
                .is_some_and(|value| *value == "true")
        {
            PathFluid::Water
        } else if self
            .block(pos)
            .is_some_and(|state| *state.name() == "minecraft:lava")
        {
            PathFluid::Other
        } else {
            PathFluid::Empty
        }
    }

    fn is_air(&self, pos: BlockPos) -> bool {
        self.block(pos).is_some_and(is_air)
    }

    fn is_water_block(&self, pos: BlockPos) -> bool {
        self.block(pos)
            .is_some_and(|state| *state.name() == "minecraft:water")
    }

    fn is_pathfindable(&self, pos: BlockPos, kind: PathComputationType) -> bool {
        match kind {
            PathComputationType::Water => self.is_water_block(pos),
            _ => self.is_air(pos),
        }
    }

    fn min_y(&self) -> i32 {
        self.0.min_section_y() * 16
    }

    fn sea_level(&self) -> i32 {
        63
    }
}

struct WireUpdate<'a, F> {
    chunk: &'a ChunkData,
    registry: &'a RegistrySnapshot,
    direct_signal: &'a dyn Fn(BlockPos) -> u8,
    redstone_change: F,
    updates: Vec<(BlockPos, u8)>,
    notifications: Vec<BlockPos>,
}

impl<F> WireUpdate<'_, F> {
    fn state(&self, [x, y, z]: BlockPos) -> Option<&crate::registry::BlockState> {
        self.registry
            .block_state(self.registry.block_id(self.chunk.block(x, y, z)?)?)
    }
}

impl<F: FnMut(u8, u8) -> u8> WireWorld for WireUpdate<'_, F> {
    fn wire_power(&self, pos: BlockPos) -> Option<u8> {
        let state = self.state(pos)?;
        if state.name != "minecraft:redstone_wire" {
            return None;
        }
        state
            .pairs()
            .find_map(|(name, value)| (name == "power").then_some(value))?
            .parse::<u8>()
            .ok()
            .filter(|&power| power <= 15)
    }

    fn conductor(&self, [x, y, z]: BlockPos) -> bool {
        self.chunk
            .block(x, y, z)
            .and_then(|state| self.registry.block_id(state))
            .and_then(|id| self.registry.block_metadata(id))
            .is_some_and(|state| state.redstone_conductor)
    }

    fn direct_signal(&self, pos: BlockPos) -> u8 {
        (self.direct_signal)(pos).min(15)
    }

    fn wire_connected(&self, pos: BlockPos, direction: Direction) -> bool {
        let key = ["down", "up", "north", "south", "west", "east"][direction as usize];
        self.state(pos).is_some_and(|state| {
            state
                .pairs()
                .any(|(name, value)| name == key && value != "none")
        })
    }

    fn set_wire_power(&mut self, pos: BlockPos, power: u8, _: bool) {
        self.updates.push((pos, power));
    }

    fn redstone_change(&mut self, _: BlockPos, old: u8, proposed: u8) -> u8 {
        (self.redstone_change)(old, proposed).min(15)
    }

    fn notify_neighbor(&mut self, pos: BlockPos, _: Option<Orientation>) {
        self.notifications.push(pos);
    }
}

/// Generates the built-in worldgen, loot and advancement registry files.
pub struct VanillaGameplayData;

impl DataProvider for VanillaGameplayData {
    fn name(&self) -> &str {
        "Vanilla worldgen, loot and advancements"
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        let pack = crate::data_worldgen_loot::vanilla().map_err(io::Error::other)?;
        for (path, value) in pack.datapack_files().map_err(io::Error::other)? {
            save_json(cache, &output.file(path)?, value)?;
        }
        Ok(())
    }
}
