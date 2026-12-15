use std::{cell::RefCell, fmt::Display, rc::Rc};

use crate::{
    chat::{Component, TranslationArg},
    nbt::Compound,
    phys::{Aabb, BlockHitResult, BlockPos, Direction, Vec3},
    properties::GameMode,
};

use super::{
    EntitySpawn, GameTestBlock, GameTestException, GameTestInfo, GameTestSequence, GameTestWorld,
    Rotation, StructureUtils, TestEntity, TestEntityId, TestId, TestItemStack, TestResult,
    WorldAction,
    messages::translated,
    structure::{offset, subtract},
};

pub struct GameTestHelper<'a> {
    pub(crate) info: &'a mut GameTestInfo,
    pub(crate) world: &'a mut dyn GameTestWorld,
}

fn id_arg(id: &TestId) -> TranslationArg {
    id.to_string().into()
}
fn number(n: i32) -> TranslationArg {
    i64::from(n).into()
}
pub(crate) fn floor_pos(v: Vec3) -> BlockPos {
    v.to_array().map(|v| v.floor() as i32)
}
pub fn bottom_center(pos: BlockPos) -> Vec3 {
    Vec3::from(pos) + Vec3::new(0.5, 0.0, 0.5)
}

impl GameTestHelper<'_> {
    pub fn world(&mut self) -> &mut dyn GameTestWorld {
        self.world
    }
    pub fn tick(&self) -> i32 {
        self.info.tick_count()
    }
    pub fn rotation(&self) -> Rotation {
        self.info.rotation()
    }
    pub fn test_direction(&self) -> Direction {
        self.absolute_direction(Direction::South)
    }
    pub fn absolute_direction(&self, direction: Direction) -> Direction {
        self.rotation().direction(direction)
    }
    pub fn dimension(&self) -> &TestId {
        self.info.dimension()
    }
    pub fn bounds(&self) -> Aabb {
        self.info
            .structure()
            .expect("test has been placed")
            .bounds()
    }
    pub fn bounds_with_padding(&self) -> Aabb {
        self.info
            .structure()
            .expect("test has been placed")
            .test_bounds()
    }
    fn origin(&self) -> BlockPos {
        self.info
            .structure()
            .expect("test has been placed")
            .origin()
    }
    pub fn absolute_pos(&self, pos: BlockPos) -> BlockPos {
        offset(self.origin(), self.rotation().block(pos))
    }
    pub fn relative_pos(&self, pos: BlockPos) -> BlockPos {
        self.rotation()
            .compose(Rotation::Clockwise180)
            .block(subtract(pos, self.origin()))
    }
    pub fn absolute_vec(&self, vec: Vec3) -> Vec3 {
        let origin = Vec3::from(self.origin());
        self.rotation().vector(origin + vec, origin)
    }
    pub fn relative_vec(&self, vec: Vec3) -> Vec3 {
        let origin = Vec3::from(self.origin());
        self.rotation().vector(vec - origin, origin)
    }
    pub fn absolute_aabb(&self, bounds: Aabb) -> Aabb {
        Aabb::from_points(
            self.absolute_vec(bounds.min.into()),
            self.absolute_vec(bounds.max.into()),
        )
    }
    pub fn relative_aabb(&self, bounds: Aabb) -> Aabb {
        Aabb::from_points(
            self.relative_vec(bounds.min.into()),
            self.relative_vec(bounds.max.into()),
        )
    }
    pub fn relative_bounds(&self) -> Aabb {
        let bounds = self.bounds();
        let mut size = std::array::from_fn(|i| bounds.max[i] - bounds.min[i]);
        if matches!(
            self.rotation(),
            Rotation::Clockwise90 | Rotation::Counterclockwise90
        ) {
            size.swap(0, 2);
        }
        Aabb::new([0.0; 3], size)
    }
    pub fn blocks_in_structure(&self) -> impl Iterator<Item = BlockPos> + use<> {
        let bounds = self.relative_bounds().contract(Vec3::splat(1.0));
        StructureUtils::blocks_between(bounds.min.map(|n| n as i32), bounds.max.map(|n| n as i32))
    }
    pub fn for_every_block_in_structure(&self, action: impl FnMut(BlockPos)) {
        self.blocks_in_structure().for_each(action);
    }

    pub fn assertion_exception(&self, message: Component) -> GameTestException {
        GameTestException::assertion(message, self.tick())
    }
    pub fn assertion_exception_at(&self, pos: BlockPos, message: Component) -> GameTestException {
        GameTestException::position(message, self.tick(), self.absolute_pos(pos), pos)
    }
    pub fn fail(&self, message: Component) -> TestResult {
        Err(self.assertion_exception(message))
    }
    pub fn fail_at(&self, pos: BlockPos, message: Component) -> TestResult {
        Err(self.assertion_exception_at(pos, message))
    }
    pub fn fail_for_entity(&self, entity: &TestEntity, message: Component) -> TestResult {
        self.fail_at(floor_pos(entity.position), message)
    }
    pub(crate) fn record_failure(&mut self, error: GameTestException) {
        self.info.fail(error);
    }
    pub fn assert_true(&self, condition: bool, message: Component) -> TestResult {
        if condition {
            Ok(())
        } else {
            self.fail(message)
        }
    }
    pub fn assert_false(&self, condition: bool, message: Component) -> TestResult {
        self.assert_true(!condition, message)
    }
    pub fn assert_value_equal<T: PartialEq + Display>(
        &self,
        actual: T,
        expected: T,
        name: Component,
    ) -> TestResult {
        if actual == expected {
            return Ok(());
        }
        self.fail(translated(
            "test.error.value_not_equal",
            vec![
                name.into(),
                expected.to_string().into(),
                actual.to_string().into(),
            ],
        ))
    }
    pub fn assert_value_in_between<T: PartialOrd + Display>(
        &self,
        low: T,
        actual: T,
        high: T,
        name: Component,
    ) -> TestResult {
        if actual >= low && actual <= high {
            return Ok(());
        }
        self.fail(translated(
            "test.error.value_not_in_between",
            vec![
                name.into(),
                low.to_string().into(),
                high.to_string().into(),
                actual.to_string().into(),
            ],
        ))
    }

    pub fn succeed(&mut self) {
        self.info.succeed(self.world);
    }
    pub fn start_sequence(&mut self) -> &mut GameTestSequence {
        self.info.create_sequence()
    }
    fn final_check(&mut self) -> TestResult {
        if self.info.final_check_added {
            return Err(GameTestException::unknown(
                "This test already has final clause",
            ));
        }
        self.info.final_check_added = true;
        Ok(())
    }
    pub fn succeed_if(
        &mut self,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> TestResult {
        self.succeed_on_tick_when(0, action)
    }
    pub fn succeed_when(
        &mut self,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> TestResult {
        self.final_check()?;
        self.start_sequence().then_wait_until(action).then_succeed();
        Ok(())
    }
    pub fn succeed_on_tick_when(
        &mut self,
        tick: i32,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) -> TestResult {
        self.final_check()?;
        self.start_sequence()
            .then_wait_until_tick(i64::from(tick), action)
            .then_succeed();
        Ok(())
    }
    pub fn fail_if(&mut self, action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static) {
        self.start_sequence()
            .then_wait_until(action)
            .then_fail(|helper| helper.assertion_exception(translated("test.error.fail", vec![])));
    }
    pub fn fail_if_ever(
        &mut self,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) {
        self.on_each_tick(action);
    }
    pub fn run_at_tick_time(
        &mut self,
        time: i64,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) {
        self.info.schedule(time, Box::new(action));
    }
    pub fn run_before_test_end(
        &mut self,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) {
        self.run_at_tick_time(i64::from(self.info.max_ticks()) - 1, action);
    }
    pub fn run_after_delay(
        &mut self,
        delay: i64,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) {
        self.run_at_tick_time(i64::from(self.tick()).wrapping_add(delay), action);
    }
    pub fn on_each_tick(
        &mut self,
        action: impl FnMut(&mut GameTestHelper<'_>) -> TestResult + 'static,
    ) {
        let action = Rc::new(RefCell::new(action));
        for tick in self.tick()..self.info.max_ticks() {
            let action = Rc::clone(&action);
            self.run_at_tick_time(i64::from(tick), move |helper| action.borrow_mut()(helper));
        }
    }

    pub fn block(&self, pos: BlockPos) -> GameTestBlock {
        self.world.block(self.dimension(), self.absolute_pos(pos))
    }
    pub fn block_entity(&self, pos: BlockPos) -> TestResult<Compound> {
        self.block(pos).block_entity.ok_or_else(|| {
            self.assertion_exception_at(pos, translated("test.error.missing_block_entity", vec![]))
        })
    }
    pub fn set_block(&mut self, pos: BlockPos, block: GameTestBlock) {
        self.world
            .set_block(self.info.dimension(), self.absolute_pos(pos), block);
    }
    pub fn set_block_facing(
        &mut self,
        pos: BlockPos,
        mut block: GameTestBlock,
        direction: Direction,
    ) {
        if let Some(facing) = block.properties.get_mut("facing") {
            *facing = format!("{direction:?}").to_lowercase();
        }
        self.set_block(pos, block);
    }
    pub fn destroy_block(&mut self, pos: BlockPos) {
        self.set_block(pos, GameTestBlock::vanilla("air"));
    }
    pub fn trigger_test_block(&mut self, pos: BlockPos) {
        self.world
            .trigger_test_block(self.info.dimension(), self.absolute_pos(pos));
    }
    pub fn assert_block_state_where(
        &self,
        pos: BlockPos,
        predicate: impl FnOnce(&GameTestBlock) -> bool,
        message: impl FnOnce(&GameTestBlock) -> Component,
    ) -> TestResult {
        let block = self.block(pos);
        if predicate(&block) {
            Ok(())
        } else {
            self.fail_at(pos, message(&block))
        }
    }
    pub fn assert_block_present(&self, kind: &TestId, pos: BlockPos) -> TestResult {
        self.assert_block_state_where(
            pos,
            |block| &block.id == kind,
            |block| {
                translated(
                    "test.error.expected_block",
                    vec![id_arg(kind), id_arg(&block.id)],
                )
            },
        )
    }
    pub fn assert_block_present_in_structure(&self, kind: &TestId) -> TestResult {
        self.assert_true(
            self.blocks_in_structure()
                .any(|pos| &self.block(pos).id == kind),
            translated("test.error.expected_block_present", vec![id_arg(kind)]),
        )
    }
    pub fn assert_block_not_present(&self, kind: &TestId, pos: BlockPos) -> TestResult {
        self.assert_block_state_where(
            pos,
            |block| &block.id != kind,
            |block| translated("test.error.unexpected_block", vec![id_arg(&block.id)]),
        )
    }
    pub fn assert_block_tag(&self, tag: &TestId, pos: BlockPos) -> TestResult {
        self.assert_block_state_where(
            pos,
            |block| block.tags.contains(tag),
            |block| {
                translated(
                    "test.error.expected_block_tag",
                    vec![id_arg(tag), id_arg(&block.id)],
                )
            },
        )
    }
    pub fn assert_block_property(
        &self,
        pos: BlockPos,
        property: &str,
        expected: &str,
    ) -> TestResult {
        let block = self.block(pos);
        let mut args = vec![property.to_owned().into(), expected.to_owned().into()];
        let key = match block.properties.get(property) {
            Some(value) if value == expected => return Ok(()),
            Some(value) => {
                args.push(value.clone().into());
                "test.error.block_property_mismatch"
            }
            None => "test.error.block_property_missing",
        };
        self.fail_at(pos, translated(key, args))
    }
    pub fn assert_block_state(&self, pos: BlockPos, expected: &GameTestBlock) -> TestResult {
        self.assert_block_state_where(
            pos,
            |block| expected.id == block.id && expected.properties == block.properties,
            |block| {
                translated(
                    "test.error.state_not_equal",
                    vec![
                        block_state_text(expected).into(),
                        block_state_text(block).into(),
                    ],
                )
            },
        )
    }
    pub fn assert_block_entity_data(
        &self,
        pos: BlockPos,
        predicate: impl FnOnce(&Compound) -> bool,
        message: impl FnOnce() -> Component,
    ) -> TestResult {
        if predicate(&self.block_entity(pos)?) {
            Ok(())
        } else {
            self.fail_at(pos, message())
        }
    }
    pub fn assert_redstone_signal(
        &self,
        pos: BlockPos,
        direction: Direction,
        predicate: impl FnOnce(i32) -> bool,
        message: impl FnOnce() -> Component,
    ) -> TestResult {
        let signal =
            self.world
                .redstone_signal(self.dimension(), self.absolute_pos(pos), direction);
        if predicate(signal) {
            Ok(())
        } else {
            self.fail_at(pos, message())
        }
    }
    pub fn assert_same_block_state(&self, from: BlockPos, to: BlockPos) -> TestResult {
        self.assert_block_state(from, &self.block(to))
    }
    pub fn assert_same_block_states(
        &self,
        min: BlockPos,
        max: BlockPos,
        to: BlockPos,
    ) -> TestResult {
        for from in StructureUtils::blocks_between(min, max) {
            self.assert_same_block_state(from, offset(to, subtract(from, min)))?;
        }
        Ok(())
    }
    pub fn succeed_when_block_present(&mut self, kind: TestId, pos: BlockPos) -> TestResult {
        self.succeed_when(move |helper| helper.assert_block_present(&kind, pos))
    }

    fn action(&mut self, action: WorldAction) -> TestResult {
        self.world
            .action(self.info.dimension(), action)
            .map_err(|error| GameTestException::unknown(error.to_string()))
    }
    pub fn press_button(&mut self, pos: BlockPos) -> TestResult {
        self.assert_block_tag(&"minecraft:buttons".parse().unwrap(), pos)?;
        self.action(WorldAction::Button(self.absolute_pos(pos)))
    }
    pub fn pull_lever(&mut self, pos: BlockPos) -> TestResult {
        self.assert_block_present(&"minecraft:lever".parse().unwrap(), pos)?;
        self.action(WorldAction::Lever(self.absolute_pos(pos)))
    }
    pub fn use_block(&mut self, pos: BlockPos, player: Option<TestEntityId>) -> TestResult {
        let player = match player {
            Some(player) => player,
            None => self.make_mock_player(GameMode::Creative)?,
        };
        let absolute = self.absolute_pos(pos);
        let hit = BlockHitResult::new(
            Aabb::from_block(absolute).center(),
            Direction::North,
            absolute,
            true,
        );
        self.use_block_with_hit(pos, player, hit)
    }
    pub fn use_block_with_hit(
        &mut self,
        pos: BlockPos,
        player: TestEntityId,
        hit: BlockHitResult,
    ) -> TestResult {
        self.action(WorldAction::UseBlock {
            position: self.absolute_pos(pos),
            player,
            hit,
        })
    }
    pub fn place_block(
        &mut self,
        pos: BlockPos,
        block: GameTestBlock,
        direction: Direction,
    ) -> TestResult {
        self.action(WorldAction::PlaceBlock(
            self.absolute_pos(pos),
            block,
            self.absolute_direction(direction),
        ))
    }
    pub fn place_at(
        &mut self,
        player: TestEntityId,
        stack: TestItemStack,
        pos: BlockPos,
        face: Direction,
    ) -> TestResult {
        self.action(WorldAction::PlaceItem(
            self.absolute_pos(offset(pos, face.step())),
            player,
            stack,
            face,
        ))
    }
    pub fn use_item_on_block(
        &mut self,
        player: TestEntityId,
        item: TestId,
        pos: BlockPos,
    ) -> TestResult {
        self.action(WorldAction::UseItem(self.absolute_pos(pos), player, item))
    }
    pub fn pulse_redstone(&mut self, pos: BlockPos, duration: i64) {
        self.set_block(pos, GameTestBlock::vanilla("redstone_block"));
        self.run_after_delay(duration, move |helper| {
            helper.destroy_block(pos);
            Ok(())
        });
    }
    pub fn random_tick(&mut self, pos: BlockPos) -> TestResult {
        self.action(WorldAction::RandomTick(self.absolute_pos(pos)))
    }
    pub fn tick_block(&mut self, pos: BlockPos) -> TestResult {
        self.action(WorldAction::BlockTick(self.absolute_pos(pos)))
    }
    pub fn tick_precipitation_at(&mut self, pos: BlockPos) -> TestResult {
        self.action(WorldAction::Precipitation(self.absolute_pos(pos)))
    }
    pub fn tick_precipitation(&mut self) -> TestResult {
        let bounds = self.relative_bounds();
        for x in bounds.min[0].floor() as i32..bounds.max[0].floor() as i32 {
            for z in bounds.min[2].floor() as i32..bounds.max[2].floor() as i32 {
                self.tick_precipitation_at([x, bounds.max[1].floor() as i32, z])?;
            }
        }
        Ok(())
    }
    pub fn height(&self, heightmap: &str, x: i32, z: i32) -> i32 {
        let [x, y, z] = self.absolute_pos([x, 0, z]);
        self.relative_pos([
            x,
            self.world.height(self.dimension(), [x, y, z], heightmap),
            z,
        ])[1]
    }
    pub fn set_time(&mut self, ticks: i64) -> TestResult {
        let dim = self.info.dimension();
        let clock = self
            .world
            .default_clock(dim)
            .ok_or_else(|| GameTestException::unknown("Dimension has no default clock"))?;
        self.world.set_clock(dim, &clock, ticks);
        Ok(())
    }
    pub fn set_biome(&mut self, biome: TestId) -> TestResult {
        self.world
            .action(
                self.info.dimension(),
                WorldAction::Biome(self.bounds_with_padding(), biome),
            )
            .map_err(|_| self.assertion_exception(translated("test.error.set_biome", vec![])))
    }

    pub fn spawn_entity(&self, kind: TestId, position: Vec3) -> GameTestEntityBuilder {
        GameTestEntityBuilder::new(kind, position)
    }
    pub fn spawn_mob(&self, kind: TestId, position: Vec3) -> GameTestMobBuilder {
        GameTestMobBuilder::new(kind, position)
    }
    pub fn spawn(&mut self, kind: TestId, position: Vec3) -> TestResult<TestEntityId> {
        self.spawn_entity(kind, position).spawn(self)
    }
    pub fn spawn_item(&mut self, item: TestId, position: Vec3) -> TestResult<TestEntityId> {
        let mut builder = self.spawn_entity("minecraft:item".parse().unwrap(), position);
        builder.item = Some(TestItemStack { id: item, count: 1 });
        builder.spawn(self)
    }
    pub fn make_mock_player(&mut self, mode: GameMode) -> TestResult<TestEntityId> {
        self.mock_player(mode, false)
    }
    pub fn make_mock_server_player(&mut self, mode: GameMode) -> TestResult<TestEntityId> {
        self.mock_player(mode, true)
    }
    pub fn make_mock_server_player_in_level(&mut self) -> TestResult<TestEntityId> {
        Err(GameTestException::unknown(
            "Unsupported in region threading",
        ))
    }
    fn mock_player(&mut self, mode: GameMode, server_player: bool) -> TestResult<TestEntityId> {
        self.world
            .create_mock_player(self.info.dimension(), mode, server_player)
            .ok_or_else(|| GameTestException::unknown("Failed to create test-mock-player"))
    }
    pub fn despawn_items(&mut self, pos: BlockPos, distance: f64) {
        for entity in self.entities_near(&"minecraft:item".parse().unwrap(), pos, distance) {
            self.discard(entity.id);
        }
    }
    pub fn hurt(&mut self, id: TestEntityId, source: TestId, amount: f32) -> TestResult {
        self.action(WorldAction::Damage(id, source, amount))
    }
    pub fn kill(&mut self, mut entity: TestEntity) {
        entity.health = 0.0;
        self.world.update_entity(self.info.dimension(), entity);
    }
    pub fn discard(&mut self, id: TestEntityId) {
        self.world.discard_entity(self.info.dimension(), id);
    }
    pub fn kill_all_entities(&mut self, predicate: impl Fn(&TestEntity) -> bool) {
        let entities = self.entities_raw(self.bounds().inflate(Vec3::splat(1.0)));
        for entity in entities
            .into_iter()
            .filter(|entity| !entity.player && predicate(entity))
        {
            self.kill(entity);
        }
    }
    pub fn make_about_to_drown(&mut self, mut entity: TestEntity) {
        entity.air = 0;
        entity.health = 0.25;
        self.world.update_entity(self.info.dimension(), entity);
    }
    pub fn with_low_health(&mut self, mut entity: TestEntity) {
        entity.health = 0.25;
        self.world.update_entity(self.info.dimension(), entity);
    }
    pub fn rotate_entity_with_test(&mut self, mut entity: TestEntity) {
        entity.rotation = entity.rotation.compose(self.rotation());
        self.world.update_entity(self.info.dimension(), entity);
    }
    pub fn move_to(&mut self, mut entity: TestEntity, position: Vec3) {
        let absolute = self.absolute_vec(position);
        let movement = absolute - entity.position;
        entity.bounds = Aabb::from_points(
            Vec3::from(entity.bounds.min) + movement,
            Vec3::from(entity.bounds.max) + movement,
        );
        entity.position = absolute;
        self.world.update_entity(self.info.dimension(), entity);
    }
    pub fn walk_to(
        &mut self,
        entity: TestEntityId,
        target: BlockPos,
        speed: f32,
    ) -> &mut GameTestSequence {
        self.start_sequence().then_execute_after(2, move |helper| {
            helper.action(WorldAction::Navigate(
                entity,
                helper.absolute_pos(target).into(),
                speed,
            ))
        })
    }
    fn entities_raw(&self, bounds: Aabb) -> Vec<TestEntity> {
        self.world.entities(self.dimension(), bounds)
    }
    fn entities_at(&self, kind: &TestId, bounds: Aabb) -> Vec<TestEntity> {
        self.entities_raw(bounds)
            .into_iter()
            .filter(|entity| &entity.kind == kind && entity.health > 0.0)
            .collect()
    }
    pub fn entities(&self, kind: &TestId) -> Vec<TestEntity> {
        self.entities_at(kind, self.bounds())
    }
    pub fn entities_near(&self, kind: &TestId, pos: BlockPos, distance: f64) -> Vec<TestEntity> {
        self.entities_at(
            kind,
            Aabb::from_block(self.absolute_pos(pos)).inflate(Vec3::splat(distance)),
        )
    }
    pub fn find_entities(&self, kind: &TestId, pos: Vec3, distance: f64) -> Vec<TestEntity> {
        let center = self.absolute_vec(pos);
        let bounds = Aabb::from_points(
            center - Vec3::splat(distance),
            center + Vec3::splat(distance),
        );
        self.entities(kind)
            .into_iter()
            .filter(|entity| entity.bounds.intersects(bounds))
            .collect()
    }
    pub fn find_closest_entity(
        &self,
        kind: &TestId,
        pos: BlockPos,
        distance: f64,
    ) -> TestResult<TestEntity> {
        let mut entities = self.find_entities(kind, bottom_center(pos), distance);
        if entities.len() == 1 {
            return Ok(entities.pop().unwrap());
        }
        let mut args = vec![id_arg(kind)];
        args.extend(pos.map(number));
        let key = if entities.is_empty() {
            "test.error.expected_entity_around"
        } else {
            args.push((entities.len() as i64).into());
            "test.error.too_many_entities"
        };
        Err(self.assertion_exception(translated(key, args)))
    }
    pub fn find_one_entity(&self, kind: &TestId) -> TestResult<TestEntity> {
        self.find_closest_entity(kind, [0; 3], f64::from(i32::MAX))
    }
    pub fn assert_entity_in_test(&self, kind: &TestId) -> TestResult {
        self.assert_true(
            !self.entities(kind).is_empty(),
            translated("test.error.expected_entity_in_test", vec![id_arg(kind)]),
        )
    }
    pub fn assert_entity_present(&self, kind: &TestId, pos: BlockPos, distance: f64) -> TestResult {
        if self.entities_near(kind, pos, distance).is_empty() {
            return self.fail_at(
                pos,
                translated("test.error.expected_entity", vec![id_arg(kind)]),
            );
        }
        Ok(())
    }
    pub fn assert_entity_in_bounds(
        &self,
        kind: &TestId,
        relative: Aabb,
        message: Component,
    ) -> TestResult {
        if self
            .entities_at(kind, self.absolute_aabb(relative))
            .is_empty()
        {
            return self.fail_at(floor_pos(relative.center()), message);
        }
        Ok(())
    }
    pub fn assert_entity_not_present(&self, kind: &TestId, pos: BlockPos) -> TestResult {
        if !self.entities_near(kind, pos, 0.0).is_empty() {
            return self.fail_at(
                pos,
                translated("test.error.unexpected_entity", vec![id_arg(kind)]),
            );
        }
        Ok(())
    }
    pub fn assert_entity_not_in_bounds(&self, kind: &TestId, relative: Option<Aabb>) -> TestResult {
        let bounds = relative.map_or_else(|| self.bounds(), |bounds| self.absolute_aabb(bounds));
        if let Some(entity) = self.entities_at(kind, bounds).first() {
            return self.fail_for_entity(
                entity,
                translated("test.error.unexpected_entity", vec![id_arg(kind)]),
            );
        }
        Ok(())
    }
    pub fn assert_entity_count(
        &self,
        kind: &TestId,
        around: Option<(BlockPos, f64)>,
        expected: i32,
    ) -> TestResult {
        let count = around
            .map_or_else(
                || self.entities(kind),
                |(pos, distance)| self.entities_near(kind, pos, distance),
            )
            .len();
        if count as i64 == i64::from(expected) {
            return Ok(());
        }
        let message = translated(
            "test.error.expected_entity_count",
            vec![number(expected), id_arg(kind), (count as i64).into()],
        );
        match around {
            Some((pos, _)) => self.fail_at(pos, message),
            None => self.fail(message),
        }
    }
    pub fn assert_entity_instance_present(
        &self,
        entity: &TestEntity,
        pos: BlockPos,
        inflate: f64,
    ) -> TestResult {
        if self
            .entities_near(&entity.kind, pos, inflate)
            .iter()
            .any(|found| found.id == entity.id)
        {
            return Ok(());
        }
        self.fail_at(
            pos,
            translated("test.error.expected_entity", vec![id_arg(&entity.kind)]),
        )
    }
    pub fn assert_entity_touching(
        &self,
        kind: &TestId,
        relative: Vec3,
        expected: bool,
    ) -> TestResult {
        let absolute = self.absolute_vec(relative);
        let found = self.entities_raw(self.bounds()).iter().any(|entity| {
            &entity.kind == kind && entity.bounds.intersects_points(absolute, absolute) == expected
        });
        let mut args = vec![id_arg(kind)];
        args.extend(
            absolute
                .to_array()
                .into_iter()
                .chain(relative.to_array())
                .map(|n| n.to_string().into()),
        );
        let key = if expected {
            "test.error.expected_entity_touching"
        } else {
            "test.error.expected_entity_not_touching"
        };
        self.assert_true(found, translated(key, args))
    }
    pub fn assert_entity_data(
        &self,
        kind: &TestId,
        relative: Aabb,
        predicate: impl Fn(&TestEntity) -> bool,
    ) -> TestResult {
        let entities = self.entities_at(kind, self.absolute_aabb(relative));
        if entities.is_empty() {
            return self.fail_at(
                floor_pos(relative.center()),
                translated("test.error.expected_entity", vec![id_arg(kind)]),
            );
        }
        for entity in &entities {
            if !predicate(entity) {
                return self.fail_for_entity(
                    entity,
                    translated(
                        "test.error.expected_entity_data_predicate",
                        vec![id_arg(kind)],
                    ),
                );
            }
        }
        Ok(())
    }
    pub fn assert_entity_data_equal<T: PartialEq + Display>(
        &self,
        kind: &TestId,
        bounds: Aabb,
        read: impl Fn(&TestEntity) -> T,
        expected: T,
    ) -> TestResult {
        let mut base = bounds.center();
        base.y = bounds.min[1];
        let pos = floor_pos(base);
        let entities = self.entities_at(kind, self.absolute_aabb(bounds));
        if entities.is_empty() {
            return self.fail_at(
                pos,
                translated("test.error.expected_entity", vec![id_arg(kind)]),
            );
        }
        for entity in &entities {
            let actual = read(entity);
            if actual != expected {
                return self.fail_at(
                    pos,
                    translated(
                        "test.error.expected_entity_data",
                        vec![expected.to_string().into(), actual.to_string().into()],
                    ),
                );
            }
        }
        Ok(())
    }
    pub fn assert_entity_property(
        &self,
        entity: &TestEntity,
        passes: bool,
        description: Component,
    ) -> TestResult {
        if passes {
            return Ok(());
        }
        self.fail_for_entity(
            entity,
            translated(
                "test.error.entity_property",
                vec![id_arg(&entity.kind), description.into()],
            ),
        )
    }
    pub fn assert_entity_property_equal<T: PartialEq + Display>(
        &self,
        entity: &TestEntity,
        read: impl FnOnce(&TestEntity) -> T,
        expected: T,
        description: Component,
    ) -> TestResult {
        let actual = read(entity);
        if actual == expected {
            return Ok(());
        }
        self.fail_for_entity(
            entity,
            translated(
                "test.error.entity_property_details",
                vec![
                    id_arg(&entity.kind),
                    description.into(),
                    actual.to_string().into(),
                    expected.to_string().into(),
                ],
            ),
        )
    }
    pub fn assert_living_entity_has_effect(
        &self,
        entity: &TestEntity,
        effect: &TestId,
        amplifier: i32,
    ) -> TestResult {
        self.assert_true(
            entity.effects.get(effect) == Some(&amplifier),
            translated(
                "test.error.expected_entity_effect",
                vec![id_arg(&entity.kind), id_arg(effect), number(amplifier)],
            ),
        )
    }
    pub fn assert_entity_item(
        &self,
        pos: BlockPos,
        kind: &TestId,
        item: &TestId,
        held: bool,
    ) -> TestResult {
        let entities = self.entities_near(kind, pos, 0.0);
        if entities.is_empty() {
            return self.fail_at(
                pos,
                translated("test.error.expected_entity", vec![id_arg(kind)]),
            );
        }
        let found = entities.iter().any(|entity| {
            if held {
                entity.held.as_ref().is_some_and(|stack| &stack.id == item)
            } else {
                entity.inventory.iter().any(|stack| &stack.id == item)
            }
        });
        if found {
            return Ok(());
        }
        let key = if held {
            "test.error.expected_entity_holding"
        } else {
            "test.error.expected_entity_having"
        };
        self.fail_at(pos, translated(key, vec![id_arg(item)]))
    }
    pub fn succeed_when_entity_present(&mut self, kind: TestId, pos: BlockPos) -> TestResult {
        self.succeed_when(move |helper| helper.assert_entity_present(&kind, pos, 0.0))
    }
    pub fn succeed_when_entity_not_present(&mut self, kind: TestId, pos: BlockPos) -> TestResult {
        self.succeed_when(move |helper| helper.assert_entity_not_present(&kind, pos))
    }
    pub fn succeed_when_entity_data(
        &mut self,
        kind: TestId,
        pos: BlockPos,
        predicate: impl Fn(&TestEntity) -> bool + 'static,
    ) -> TestResult {
        self.succeed_when(move |helper| {
            helper.assert_entity_data(&kind, Aabb::from_block(pos), &predicate)
        })
    }

    pub fn assert_item_entity_count(
        &self,
        item: &TestId,
        pos: BlockPos,
        distance: f64,
        expected: i32,
    ) -> TestResult {
        let count = self
            .entities_near(&"minecraft:item".parse().unwrap(), pos, distance)
            .into_iter()
            .filter_map(|entity| entity.item)
            .filter(|stack| &stack.id == item)
            .map(|stack| stack.count)
            .sum();
        if expected == count {
            return Ok(());
        }
        self.fail_at(
            pos,
            translated(
                "test.error.expected_items_count",
                vec![number(expected), id_arg(item), number(count)],
            ),
        )
    }
    pub fn assert_item_entity(
        &self,
        item: &TestId,
        around: Option<(BlockPos, f64)>,
        present: bool,
    ) -> TestResult {
        let kind = "minecraft:item".parse().unwrap();
        let found = around
            .map_or_else(
                || self.entities(&kind),
                |(pos, distance)| self.entities_near(&kind, pos, distance),
            )
            .iter()
            .any(|entity| entity.item.as_ref().is_some_and(|stack| &stack.id == item));
        if found == present {
            return Ok(());
        }
        let key = if present {
            "test.error.expected_item"
        } else {
            "test.error.unexpected_item"
        };
        let message = translated(key, vec![id_arg(item)]);
        match around {
            Some((pos, _)) => self.fail_at(pos, message),
            None => self.fail(message),
        }
    }

    fn container(&self, pos: BlockPos) -> TestResult<Vec<TestItemStack>> {
        let block = self.block(pos);
        block.container.ok_or_else(|| {
            let message = if block.block_entity.is_some() {
                translated("test.error.wrong_block_entity", vec![id_arg(&block.id)])
            } else {
                translated("test.error.missing_block_entity", vec![])
            };
            self.assertion_exception_at(pos, message)
        })
    }
    pub fn assert_container_empty(&self, pos: BlockPos) -> TestResult {
        if self.container(pos)?.iter().all(|stack| stack.count <= 0) {
            return Ok(());
        }
        self.fail_at(
            pos,
            translated("test.error.expected_empty_container", vec![]),
        )
    }
    pub fn assert_container_contains(
        &self,
        pos: BlockPos,
        item: &TestId,
        single: bool,
    ) -> TestResult {
        let count: i32 = self
            .container(pos)?
            .iter()
            .filter(|stack| &stack.id == item)
            .map(|stack| stack.count)
            .sum();
        if if single { count == 1 } else { count > 0 } {
            return Ok(());
        }
        let key = if single {
            "test.error.expected_container_contents_single"
        } else {
            "test.error.expected_container_contents"
        };
        self.fail_at(pos, translated(key, vec![id_arg(item)]))
    }
    pub fn assert_at_tick_time_container_contains(
        &mut self,
        tick: i64,
        pos: BlockPos,
        item: TestId,
    ) {
        self.run_at_tick_time(tick, move |helper| {
            helper.assert_container_contains(pos, &item, true)
        });
    }
    pub fn assert_at_tick_time_container_empty(&mut self, tick: i64, pos: BlockPos) {
        self.run_at_tick_time(tick, move |helper| helper.assert_container_empty(pos));
    }
}

fn block_state_text(block: &GameTestBlock) -> String {
    let properties = block
        .properties
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(",");
    if properties.is_empty() {
        block.id.to_string()
    } else {
        format!("{}[{properties}]", block.id)
    }
}

pub struct GameTestEntityBuilder {
    kind: TestId,
    position: Vec3,
    spawn_reason: Option<TestId>,
    rotation: Option<Rotation>,
    persistent: bool,
    free_will: bool,
    player: bool,
    item: Option<TestItemStack>,
}
impl GameTestEntityBuilder {
    pub fn new(kind: TestId, position: Vec3) -> Self {
        Self {
            kind,
            position,
            spawn_reason: None,
            rotation: None,
            persistent: true,
            free_will: true,
            player: false,
            item: None,
        }
    }
    pub fn spawn_reason(mut self, value: Option<TestId>) -> Self {
        self.spawn_reason = value;
        self
    }
    pub fn rotation(mut self, value: Option<Rotation>) -> Self {
        self.rotation = value;
        self
    }
    pub fn require_persistence(mut self, value: bool) -> Self {
        self.persistent = value;
        self
    }
    pub fn spawn(&self, helper: &mut GameTestHelper<'_>) -> TestResult<TestEntityId> {
        let spawn = EntitySpawn {
            kind: self.kind.clone(),
            position: helper.absolute_vec(self.position),
            rotation: helper.rotation().compose(self.rotation.unwrap_or_default()),
            spawn_reason: self.spawn_reason.clone(),
            persistent: self.persistent,
            free_will: self.free_will,
            player: self.player,
            item: self.item.clone(),
        };
        helper
            .world
            .spawn_entity(helper.info.dimension(), spawn)
            .ok_or_else(|| {
                helper.assertion_exception_at(
                    floor_pos(self.position),
                    translated("test.error.spawn_failure", vec![id_arg(&self.kind)]),
                )
            })
    }
    pub fn spawn_many(
        &self,
        helper: &mut GameTestHelper<'_>,
        amount: i32,
    ) -> TestResult<Vec<TestEntityId>> {
        (0..amount).map(|_| self.spawn(helper)).collect()
    }
}

pub struct GameTestMobBuilder(GameTestEntityBuilder);
impl GameTestMobBuilder {
    pub fn new(kind: TestId, position: Vec3) -> Self {
        Self(GameTestEntityBuilder::new(kind, position))
    }
    pub fn with_no_free_will(mut self) -> Self {
        self.0.free_will = false;
        self
    }
    pub fn spawn_reason(self, value: Option<TestId>) -> Self {
        Self(self.0.spawn_reason(value))
    }
    pub fn rotation(self, value: Option<Rotation>) -> Self {
        Self(self.0.rotation(value))
    }
    pub fn require_persistence(self, value: bool) -> Self {
        Self(self.0.require_persistence(value))
    }
    pub fn spawn(&self, helper: &mut GameTestHelper<'_>) -> TestResult<TestEntityId> {
        self.0.spawn(helper)
    }
    pub fn spawn_many(
        &self,
        helper: &mut GameTestHelper<'_>,
        amount: i32,
    ) -> TestResult<Vec<TestEntityId>> {
        self.0.spawn_many(helper, amount)
    }
}
