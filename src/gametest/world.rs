use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use crate::{
    chat::Component,
    nbt::Compound,
    phys::{Aabb, BlockHitResult, BlockPos, Direction, Vec3},
    properties::GameMode,
};

use super::{
    ClockHolder, GameRuleValue, GlobalPos, Rotation, StructureUtils, TestDifficulty, TestId,
    TestStructure, Weather, data::invalid,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestBlockMode {
    Start,
    Accept,
    Fail,
    Log,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestBlockSignal {
    pub mode: TestBlockMode,
    pub triggered: bool,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameTestBlock {
    pub id: TestId,
    pub properties: BTreeMap<String, String>,
    pub tags: BTreeSet<TestId>,
    pub block_entity: Option<Compound>,
    pub container: Option<Vec<TestItemStack>>,
    pub test_signal: Option<TestBlockSignal>,
    pub redstone: i32,
}

impl GameTestBlock {
    pub fn new(id: TestId) -> Self {
        Self {
            id,
            properties: BTreeMap::new(),
            tags: BTreeSet::new(),
            block_entity: None,
            container: None,
            test_signal: None,
            redstone: 0,
        }
    }

    pub(crate) fn vanilla(path: &str) -> Self {
        Self::new(path.parse().expect("valid vanilla identifier"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestItemStack {
    pub id: TestId,
    pub count: i32,
}

pub type TestEntityId = u64;

#[derive(Clone, Debug)]
pub struct TestEntity {
    pub id: TestEntityId,
    pub kind: TestId,
    pub position: Vec3,
    pub bounds: Aabb,
    pub rotation: Rotation,
    pub spawn_reason: Option<TestId>,
    pub persistent: bool,
    pub free_will: bool,
    pub health: f32,
    pub air: i32,
    pub player: bool,
    pub item: Option<TestItemStack>,
    pub held: Option<TestItemStack>,
    pub inventory: Vec<TestItemStack>,
    pub effects: BTreeMap<TestId, i32>,
    pub data: Compound,
}

#[derive(Clone, Debug)]
pub struct EntitySpawn {
    pub kind: TestId,
    pub position: Vec3,
    pub rotation: Rotation,
    pub spawn_reason: Option<TestId>,
    pub persistent: bool,
    pub free_will: bool,
    pub player: bool,
    pub item: Option<TestItemStack>,
}

#[derive(Clone, Debug)]
pub enum WorldAction {
    Button(BlockPos),
    Lever(BlockPos),
    PlaceBlock(BlockPos, GameTestBlock, Direction),
    UseBlock {
        position: BlockPos,
        player: TestEntityId,
        hit: BlockHitResult,
    },
    PlaceItem(BlockPos, TestEntityId, TestItemStack, Direction),
    UseItem(BlockPos, TestEntityId, TestId),
    RandomTick(BlockPos),
    BlockTick(BlockPos),
    Precipitation(BlockPos),
    Biome(Aabb, TestId),
    Damage(TestEntityId, TestId, f32),
    Navigate(TestEntityId, Vec3, f32),
}

#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "Preserve the public variant payloads and match patterns"
)]
pub enum TestStatus {
    Cleared,
    Running,
    Success,
    Error(Component),
}

/// Adapter between the GameTest lifecycle and the owning world's state.
pub trait GameTestWorld {
    fn dimensions(&self) -> Vec<TestId>;
    fn structure_size(&self, dimension: &TestId, structure: &TestId) -> Option<BlockPos>;
    fn find_structures(&self, dimension: &TestId) -> Vec<TestStructure>;
    fn install_test_structure(&mut self, structure: &TestStructure) -> io::Result<()>;
    fn place_template(&mut self, structure: &TestStructure, template: &TestId) -> bool;
    fn test_structure(&self, anchor: &GlobalPos) -> Option<TestStructure> {
        self.find_structures(&anchor.dimension)
            .into_iter()
            .find(|structure| &structure.anchor == anchor)
    }
    fn destroy_test_structure(&mut self, anchor: &GlobalPos);
    fn set_test_status(&mut self, anchor: &GlobalPos, status: TestStatus);
    fn mark_test_error(&mut self, anchor: &GlobalPos, position: BlockPos, message: Component);
    fn chunks_ticking(&self, dimension: &TestId, bounds: Aabb) -> bool;
    fn force_chunks(&mut self, dimension: &TestId, bounds: Aabb);
    fn unforce_chunks(&mut self, dimension: &TestId);
    fn clear_ticks_and_events(&mut self, dimension: &TestId, bounds: Aabb);
    fn height(&self, dimension: &TestId, at: BlockPos, heightmap: &str) -> i32;
    fn export_template(&mut self, dimension: &TestId, template: &TestId) -> io::Result<()>;
    fn send_message(&mut self, message: Component);
    fn set_test_respawn(&mut self, _dimension: &TestId, _pos: BlockPos) {}
    fn highlight_test_position(&mut self, _absolute: BlockPos, _relative: BlockPos) {}
    fn reset_test_markers(&mut self, _anchor: &GlobalPos) {}
    fn save_test_template(
        &mut self,
        _structure: &TestStructure,
        _template: &TestId,
    ) -> io::Result<()> {
        Err(invalid("Saving test templates is disabled"))
    }

    fn block(&self, dimension: &TestId, pos: BlockPos) -> GameTestBlock;
    fn set_block(&mut self, dimension: &TestId, pos: BlockPos, block: GameTestBlock);
    fn trigger_test_block(&mut self, dimension: &TestId, pos: BlockPos);
    fn action(&mut self, dimension: &TestId, action: WorldAction) -> io::Result<()>;
    fn redstone_signal(&self, dimension: &TestId, pos: BlockPos, _direction: Direction) -> i32 {
        self.block(dimension, pos).redstone
    }
    fn entities(&self, dimension: &TestId, bounds: Aabb) -> Vec<TestEntity>;
    fn spawn_entity(&mut self, dimension: &TestId, spawn: EntitySpawn) -> Option<TestEntityId>;
    fn update_entity(&mut self, dimension: &TestId, entity: TestEntity);
    fn create_mock_player(
        &mut self,
        _dimension: &TestId,
        _mode: GameMode,
        _server_player: bool,
    ) -> Option<TestEntityId> {
        None
    }
    fn discard_entity(&mut self, dimension: &TestId, entity: TestEntityId);

    fn set_clock(&mut self, dimension: &TestId, clock: &ClockHolder, time: i64) -> i64;
    fn default_clock(&self, dimension: &TestId) -> Option<ClockHolder>;
    fn set_difficulty(&mut self, dimension: &TestId, difficulty: TestDifficulty) -> TestDifficulty;
    fn set_game_rule(
        &mut self,
        dimension: &TestId,
        key: &TestId,
        value: Option<GameRuleValue>,
    ) -> Option<GameRuleValue>;
    fn set_timelines(&mut self, dimension: &TestId, timelines: Vec<TestId>) -> Vec<TestId>;
    fn set_weather(&mut self, dimension: &TestId, weather: Weather) -> Weather;
    fn reset_weather_cycle(&mut self, dimension: &TestId);
    fn run_environment_function(&mut self, dimension: &TestId, id: &TestId);

    fn discard_non_players(&mut self, dimension: &TestId, bounds: Aabb) {
        for entity in self
            .entities(dimension, bounds)
            .into_iter()
            .filter(|entity| !entity.player)
        {
            self.discard_entity(dimension, entity.id);
        }
    }

    fn clear_structure_space(&mut self, dimension: &TestId, bounds: Aabb) {
        let max = bounds.max.map(|n| n as i32 - 1);
        for pos in super::StructureUtils::blocks_between(bounds.min.map(|n| n as i32), max) {
            self.set_block(dimension, pos, GameTestBlock::vanilla("air"));
        }
        self.clear_ticks_and_events(dimension, bounds);
        self.discard_non_players(dimension, bounds);
    }

    fn encase_structure(&mut self, structure: &TestStructure) {
        let dimension = &structure.anchor.dimension;
        for pos in structure.boundary() {
            if self.block(dimension, pos).id.as_str() != "minecraft:test_instance_block" {
                self.set_block(dimension, pos, GameTestBlock::vanilla("barrier"));
            }
        }
    }

    fn remove_barriers(&mut self, structure: &TestStructure) {
        let dimension = &structure.anchor.dimension;
        for pos in structure.boundary() {
            if self.block(dimension, pos).id.as_str() == "minecraft:barrier" {
                self.set_block(dimension, pos, GameTestBlock::vanilla("air"));
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct TestTemplate {
    pub size: BlockPos,
    pub blocks: BTreeMap<BlockPos, GameTestBlock>,
}

#[derive(Default)]
pub struct MemoryGameTestWorld {
    pub levels: BTreeMap<TestId, MemoryTestLevel>,
    pub templates: BTreeMap<TestId, TestTemplate>,
    pub messages: Vec<Component>,
    pub exports: Vec<TestId>,
    pub highlights: Vec<(BlockPos, BlockPos)>,
    pub respawn: Option<GlobalPos>,
    pub functions: Vec<(TestId, TestId)>,
    pub actions: Vec<(TestId, WorldAction)>,
    pub clocks: BTreeMap<TestId, i64>,
    next_entity: TestEntityId,
}

#[derive(Default)]
pub struct MemoryTestLevel {
    pub blocks: BTreeMap<BlockPos, GameTestBlock>,
    pub structures: BTreeMap<BlockPos, TestStructure>,
    pub statuses: BTreeMap<BlockPos, TestStatus>,
    pub markers: Vec<(BlockPos, BlockPos, Component)>,
    pub rules: BTreeMap<TestId, GameRuleValue>,
    pub timelines: Vec<TestId>,
    pub weather: Weather,
    pub difficulty: TestDifficulty,
    pub entities: BTreeMap<TestEntityId, TestEntity>,
    pub mock_players: BTreeMap<TestEntityId, TestEntity>,
    pub forced_chunks: BTreeSet<[i32; 2]>,
    pub surface_y: i32,
    pub pause_chunks: bool,
}

impl GameTestWorld for MemoryGameTestWorld {
    fn dimensions(&self) -> Vec<TestId> {
        self.levels.keys().cloned().collect()
    }
    fn structure_size(&self, _dimension: &TestId, template: &TestId) -> Option<BlockPos> {
        self.templates.get(template).map(|template| template.size)
    }
    fn find_structures(&self, dim: &TestId) -> Vec<TestStructure> {
        self.levels
            .get(dim)
            .into_iter()
            .flat_map(|level| level.structures.values().cloned())
            .collect()
    }
    fn install_test_structure(&mut self, structure: &TestStructure) -> io::Result<()> {
        let dim = &structure.anchor.dimension;
        let pos = structure.anchor.pos;
        let level = self
            .levels
            .get_mut(dim)
            .ok_or_else(|| invalid(format!("Missing level for dimension: {dim}")))?;
        level.structures.insert(pos, structure.clone());
        level.statuses.insert(pos, TestStatus::Cleared);
        level
            .blocks
            .insert(pos, GameTestBlock::vanilla("test_instance_block"));
        Ok(())
    }
    fn place_template(&mut self, structure: &TestStructure, template: &TestId) -> bool {
        let Some(template) = self.templates.get(template).cloned() else {
            return false;
        };
        let dimension = &structure.anchor.dimension;
        self.force_chunks(dimension, structure.bounds());
        self.clear_structure_space(dimension, structure.test_bounds());
        for (pos, mut block) in template.blocks {
            if let Some(facing) = block.properties.get_mut("facing") {
                let directions = ["down", "up", "north", "south", "west", "east"];
                if let Some(i) = directions.iter().position(|name| name == facing) {
                    let rotated = structure.rotation.direction(Direction::ALL[i]);
                    *facing = directions[rotated as usize].into();
                }
            }
            self.set_block(
                dimension,
                super::structure::offset(structure.origin(), structure.rotation.block(pos)),
                block,
            );
        }
        true
    }
    fn destroy_test_structure(&mut self, anchor: &GlobalPos) {
        if let Some(level) = self.levels.get_mut(&anchor.dimension) {
            level.structures.remove(&anchor.pos);
            level.blocks.remove(&anchor.pos);
            level.statuses.remove(&anchor.pos);
            level.markers.retain(|(test, _, _)| *test != anchor.pos);
        }
    }
    fn set_test_status(&mut self, anchor: &GlobalPos, status: TestStatus) {
        if let Some(level) = self.levels.get_mut(&anchor.dimension) {
            level.statuses.insert(anchor.pos, status);
        }
    }
    fn mark_test_error(&mut self, anchor: &GlobalPos, position: BlockPos, message: Component) {
        if let Some(level) = self.levels.get_mut(&anchor.dimension) {
            level.markers.push((anchor.pos, position, message));
        }
    }
    fn chunks_ticking(&self, dim: &TestId, _bounds: Aabb) -> bool {
        self.levels
            .get(dim)
            .is_some_and(|level| !level.pause_chunks)
    }
    fn force_chunks(&mut self, dim: &TestId, bounds: Aabb) {
        if let Some(level) = self.levels.get_mut(dim) {
            for x in (bounds.min[0] as i32 >> 4)..=((bounds.max[0] as i32 - 1) >> 4) {
                for z in (bounds.min[2] as i32 >> 4)..=((bounds.max[2] as i32 - 1) >> 4) {
                    level.forced_chunks.insert([x, z]);
                }
            }
        }
    }
    fn unforce_chunks(&mut self, dim: &TestId) {
        if let Some(level) = self.levels.get_mut(dim) {
            level.forced_chunks.clear();
        }
    }
    fn clear_ticks_and_events(&mut self, _dim: &TestId, _bounds: Aabb) {}
    fn height(&self, dim: &TestId, _at: BlockPos, _heightmap: &str) -> i32 {
        self.levels.get(dim).map_or(0, |level| level.surface_y)
    }
    fn export_template(&mut self, _dim: &TestId, template: &TestId) -> io::Result<()> {
        if !self.templates.contains_key(template) {
            return Err(invalid(format!("Could not find structure {template}")));
        }
        self.exports.push(template.clone());
        Ok(())
    }
    fn send_message(&mut self, message: Component) {
        self.messages.push(message);
    }
    fn set_test_respawn(&mut self, dimension: &TestId, pos: BlockPos) {
        self.respawn = Some(GlobalPos {
            dimension: dimension.clone(),
            pos,
        });
    }
    fn highlight_test_position(&mut self, absolute: BlockPos, relative: BlockPos) {
        self.highlights.push((absolute, relative));
    }
    fn reset_test_markers(&mut self, anchor: &GlobalPos) {
        if let Some(level) = self.levels.get_mut(&anchor.dimension) {
            level.markers.retain(|(test, _, _)| *test != anchor.pos);
        }
    }
    fn save_test_template(
        &mut self,
        structure: &TestStructure,
        template: &TestId,
    ) -> io::Result<()> {
        let origin = structure.north_west();
        let size = structure.size;
        let blocks = StructureUtils::blocks_between([0; 3], size.map(|n| n - 1))
            .filter_map(|pos| {
                let block = self.block(
                    &structure.anchor.dimension,
                    super::structure::offset(origin, pos),
                );
                (block.id.as_str() != "minecraft:air").then_some((pos, block))
            })
            .collect();
        self.templates
            .insert(template.clone(), TestTemplate { size, blocks });
        Ok(())
    }
    fn block(&self, dim: &TestId, pos: BlockPos) -> GameTestBlock {
        self.levels
            .get(dim)
            .and_then(|level| level.blocks.get(&pos))
            .cloned()
            .unwrap_or_else(|| GameTestBlock::vanilla("air"))
    }
    fn set_block(&mut self, dim: &TestId, pos: BlockPos, block: GameTestBlock) {
        if let Some(level) = self.levels.get_mut(dim) {
            if block.id.as_str() == "minecraft:air" {
                level.blocks.remove(&pos);
            } else {
                level.blocks.insert(pos, block);
            }
        }
    }
    fn trigger_test_block(&mut self, dim: &TestId, pos: BlockPos) {
        let mut block = self.block(dim, pos);
        if let Some(signal) = &mut block.test_signal {
            match signal.mode {
                TestBlockMode::Start => {
                    block.properties.insert("powered".into(), "true".into());
                    block.redstone = 15;
                }
                _ => signal.triggered = true,
            }
            if matches!(signal.mode, TestBlockMode::Log | TestBlockMode::Start)
                && !signal.message.trim().is_empty()
            {
                let mode = if signal.mode == TestBlockMode::Start {
                    "start"
                } else {
                    "log"
                };
                let [x, y, z] = pos;
                self.send_message(Component::literal(format!(
                    "Test {mode} (at BlockPos{{x={x}, y={y}, z={z}}}): {}",
                    signal.message
                )));
            }
            self.set_block(dim, pos, block);
        }
    }
    fn action(&mut self, dim: &TestId, action: WorldAction) -> io::Result<()> {
        match &action {
            WorldAction::Button(pos) | WorldAction::Lever(pos) => {
                let mut block = self.block(dim, *pos);
                let on = matches!(action, WorldAction::Button(_))
                    || block
                        .properties
                        .get("powered")
                        .is_none_or(|value| value == "false");
                block.properties.insert("powered".into(), on.to_string());
                block.redstone = if on { 15 } else { 0 };
                self.set_block(dim, *pos, block);
            }
            WorldAction::PlaceBlock(pos, block, _) => self.set_block(dim, *pos, block.clone()),
            WorldAction::Damage(id, _, damage) => {
                if let Some(entity) = self
                    .levels
                    .get_mut(dim)
                    .and_then(|level| level.entities.get_mut(id))
                {
                    entity.health -= damage;
                }
            }
            _ => {}
        }
        self.actions.push((dim.clone(), action));
        Ok(())
    }
    fn entities(&self, dim: &TestId, bounds: Aabb) -> Vec<TestEntity> {
        self.levels
            .get(dim)
            .into_iter()
            .flat_map(|level| level.entities.values())
            .filter(|entity| bounds.intersects(entity.bounds))
            .cloned()
            .collect()
    }
    fn spawn_entity(&mut self, dim: &TestId, spawn: EntitySpawn) -> Option<TestEntityId> {
        let level = self.levels.get_mut(dim)?;
        self.next_entity += 1;
        let id = self.next_entity;
        let bounds = Aabb::from_points(
            spawn.position - Vec3::new(0.3, 0.0, 0.3),
            spawn.position + Vec3::new(0.3, 1.8, 0.3),
        );
        level.entities.insert(
            id,
            TestEntity {
                id,
                kind: spawn.kind,
                position: spawn.position,
                bounds,
                rotation: spawn.rotation,
                spawn_reason: spawn.spawn_reason,
                persistent: spawn.persistent,
                free_will: spawn.free_will,
                player: spawn.player,
                health: 20.0,
                air: 300,
                item: spawn.item,
                held: None,
                inventory: Vec::new(),
                effects: BTreeMap::new(),
                data: Compound::new(),
            },
        );
        Some(id)
    }
    fn update_entity(&mut self, dim: &TestId, entity: TestEntity) {
        if let Some(level) = self.levels.get_mut(dim) {
            if let Some(mock) = level.mock_players.get_mut(&entity.id) {
                *mock = entity;
            } else {
                level.entities.insert(entity.id, entity);
            }
        }
    }
    fn discard_entity(&mut self, dim: &TestId, id: TestEntityId) {
        if let Some(level) = self.levels.get_mut(dim) {
            level.entities.remove(&id);
            level.mock_players.remove(&id);
        }
    }
    fn create_mock_player(
        &mut self,
        dim: &TestId,
        mode: GameMode,
        server_player: bool,
    ) -> Option<TestEntityId> {
        let spawn = EntitySpawn {
            kind: "minecraft:player".parse().unwrap(),
            position: Vec3::ZERO,
            rotation: Rotation::None,
            spawn_reason: None,
            persistent: false,
            free_will: false,
            player: true,
            item: None,
        };
        let id = self.spawn_entity(dim, spawn)?;
        let level = self.levels.get_mut(dim)?;
        let mut entity = level.entities.remove(&id)?;
        entity.data.insert(
            "game_mode",
            crate::nbt::Tag::String(format!("{mode:?}").to_lowercase().into()),
        );
        entity.data.insert(
            "server_player",
            crate::nbt::Tag::Byte(i8::from(server_player)),
        );
        level.mock_players.insert(id, entity);
        Some(id)
    }
    fn set_clock(&mut self, _dim: &TestId, clock: &ClockHolder, time: i64) -> i64 {
        self.clocks.insert(clock.clone(), time).unwrap_or_default()
    }
    fn default_clock(&self, dim: &TestId) -> Option<ClockHolder> {
        self.levels
            .contains_key(dim)
            .then(|| "minecraft:overworld".parse().unwrap())
    }
    fn set_difficulty(&mut self, dim: &TestId, value: TestDifficulty) -> TestDifficulty {
        std::mem::replace(
            &mut self.levels.entry(dim.clone()).or_default().difficulty,
            value,
        )
    }
    fn set_game_rule(
        &mut self,
        dim: &TestId,
        key: &TestId,
        value: Option<GameRuleValue>,
    ) -> Option<GameRuleValue> {
        let rules = &mut self.levels.entry(dim.clone()).or_default().rules;
        match value {
            Some(value) => rules.insert(key.clone(), value),
            None => rules.remove(key),
        }
    }
    fn set_timelines(&mut self, dim: &TestId, value: Vec<TestId>) -> Vec<TestId> {
        std::mem::replace(
            &mut self.levels.entry(dim.clone()).or_default().timelines,
            value,
        )
    }
    fn set_weather(&mut self, dim: &TestId, value: Weather) -> Weather {
        std::mem::replace(
            &mut self.levels.entry(dim.clone()).or_default().weather,
            value,
        )
    }
    fn reset_weather_cycle(&mut self, _dim: &TestId) {}
    fn run_environment_function(&mut self, dim: &TestId, id: &TestId) {
        self.functions.push((dim.clone(), id.clone()));
    }
}
