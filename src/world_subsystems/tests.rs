use super::{
    alternate_current as ac, gameevent as events, lighting as light, pathfinder as path, portal,
    redstone as rs, saveddata, timers,
};
use crate::{
    nbt,
    phys::{BlockPos, Direction, Vec3},
    registry::RegistrySnapshot,
};
use Direction::{East, North, South, Up, West};
use events::GameEventListenerRegistry;
use rs::{NeighborUpdater, RedstoneWireEvaluator};
use std::collections::{HashMap, HashSet};

#[test]
fn orientation_indices_and_symmetries() {
    let fronts = [
        [South, North, East, West],
        [South, North, East, West],
        [East, West, Up, Direction::Down],
        [East, West, Up, Direction::Down],
        [South, North, Up, Direction::Down],
        [South, North, Up, Direction::Down],
    ];
    let mut axes = HashSet::new();
    for index in 0..rs::Orientation::COUNT {
        let orientation = rs::Orientation::from_index(index).unwrap();
        assert_eq!(orientation.index(), index);
        assert_eq!(orientation.up(), Direction::ALL[usize::from(index / 8)]);
        assert_eq!(
            orientation.front(),
            fronts[usize::from(index / 8)][usize::from(index / 2 % 4)]
        );
        let mut bytes = Vec::new();
        orientation.write(&mut bytes);
        assert_eq!(
            rs::Orientation::read(&mut bytes.as_slice()).unwrap(),
            orientation
        );

        assert_eq!(orientation.with_mirror().index(), index ^ 1);
        assert_eq!(
            orientation.with_mirror().side(),
            orientation.side().opposite()
        );
        assert_eq!(
            orientation.with_front(orientation.up()).up(),
            orientation.front().opposite()
        );
        assert_eq!(
            orientation.with_up(orientation.front()).front(),
            orientation.up().opposite()
        );
        assert_eq!(
            orientation.with_front_preserve_up(orientation.up()),
            orientation
        );
        assert_eq!(
            orientation
                .directions()
                .into_iter()
                .collect::<HashSet<_>>()
                .len(),
            6
        );
        axes.insert((orientation.up(), orientation.front()));
    }
    assert_eq!(axes.len(), 24);
    let orientation = rs::Orientation::of(Up, North, rs::SideBias::Left).unwrap();
    assert_eq!(orientation.index(), 10);
    assert_eq!(orientation.left(), West);
    assert_eq!(orientation.right(), East);
}

#[derive(Default)]
struct NeighborWorld {
    visited: Vec<(BlockPos, BlockPos)>,
    skipped: Vec<BlockPos>,
    unloaded: Option<BlockPos>,
}

impl rs::NeighborUpdateWorld for NeighborWorld {
    type State = ();
    type Block = ();

    fn state(&self, _: BlockPos) {}
    fn loaded_state(&self, pos: BlockPos) -> Option<()> {
        (self.unloaded != Some(pos)).then_some(())
    }
    fn skipped(&mut self, pos: BlockPos) {
        self.skipped.push(pos);
    }

    fn run_update(
        &mut self,
        update: rs::NeighborUpdate<(), ()>,
        source: BlockPos,
        schedule: &mut dyn NeighborUpdater<Self>,
    ) {
        let rs::NeighborUpdate::Full { pos, .. } = update else {
            panic!("expected a block update")
        };
        self.visited.push((pos, source));
        let mut add = |pos| {
            schedule.submit(
                self,
                rs::NeighborUpdate::Simple {
                    pos,
                    block: (),
                    orientation: None,
                },
            )
        };
        if pos == [-1, 0, 0] {
            add([5, 0, 0]);
            add([6, 0, 0]);
        }
        if pos == [5, 0, 0] {
            add([7, 0, 0]);
            add([8, 0, 0]);
        }
    }
}

#[test]
fn collecting_resumes_parent_after_depth_first_chain() {
    let mut world = NeighborWorld {
        unloaded: Some([0, -1, 0]),
        ..Default::default()
    };
    let mut updater = rs::CollectingNeighborUpdater::new(4);
    let root = [0, 0, 0];
    updater.submit(
        &mut world,
        rs::NeighborUpdate::Multiple {
            pos: root,
            block: (),
            skip: Some(South),
            orientation: None,
        },
    );
    assert_eq!(
        world.visited,
        [
            ([-1, 0, 0], root),
            ([5, 0, 0], [5, 0, 0]),
            ([7, 0, 0], [7, 0, 0]),
            ([6, 0, 0], [6, 0, 0]),
            ([1, 0, 0], root),
            ([0, 1, 0], root),
            ([0, 0, -1], root),
        ]
    );
    assert_eq!(world.skipped, [[8, 0, 0]]);
    updater.submit(
        &mut world,
        rs::NeighborUpdate::Simple {
            pos: [8, 0, 0],
            block: (),
            orientation: None,
        },
    );
    assert_eq!(world.visited.last(), Some(&([8, 0, 0], [8, 0, 0])));
}

#[derive(Default)]
struct DustWorld {
    wires: HashMap<BlockPos, u8>,
    source: bool,
    writes: Vec<(BlockPos, u8, bool)>,
    notifications: Vec<BlockPos>,
    blocks: HashSet<BlockPos>,
}

impl rs::WireWorld for DustWorld {
    fn wire_power(&self, pos: BlockPos) -> Option<u8> {
        self.wires.get(&pos).copied()
    }
    fn conductor(&self, _: BlockPos) -> bool {
        false
    }
    fn direct_signal(&self, pos: BlockPos) -> u8 {
        if self.source && pos == [0, 0, 0] {
            15
        } else {
            0
        }
    }
    fn wire_connected(&self, _: BlockPos, _: Direction) -> bool {
        true
    }
    fn set_wire_power(&mut self, pos: BlockPos, power: u8, shapes: bool) {
        self.wires.insert(pos, power);
        self.writes.push((pos, power, shapes));
    }
    fn notify_neighbor(&mut self, pos: BlockPos, _: Option<rs::Orientation>) {
        self.notifications.push(pos);
    }
}

impl ac::WireLevel for DustWorld {
    fn node(&self, pos: BlockPos) -> ac::Node {
        let power = self.wires.get(&pos).copied();
        let signal_source = self.source && pos == [-1, 0, 0];
        ac::Node {
            pos,
            wire_power: power,
            signal_source,
            conductor: false,
            air: power.is_none() && !signal_source && !self.blocks.contains(&pos),
        }
    }
    fn can_survive(&self, _: BlockPos) -> bool {
        true
    }
    fn weak_signal(&self, _: BlockPos, _: Direction) -> u8 {
        15
    }
    fn direct_signal(&self, _: BlockPos, _: Direction) -> u8 {
        0
    }
    fn set_wire_state(&mut self, pos: BlockPos, power: u8, shapes: bool) -> bool {
        if self.wires[&pos] == power {
            return false;
        }
        rs::WireWorld::set_wire_power(self, pos, power, shapes);
        true
    }
    fn break_wire(&mut self, pos: BlockPos) {
        self.wires.remove(&pos);
    }
    fn update_shape(&mut self, _: BlockPos, _: Direction, _: BlockPos, _: u8, _: bool) {}
    fn update_neighbor(&mut self, pos: BlockPos, _: BlockPos) {
        self.notifications.push(pos);
    }
}

#[test]
fn experimental_wire_evaluator_turns_off_and_repowers() {
    let mut evaluator = rs::ExperimentalRedstoneWireEvaluator::default();
    let mut world = DustWorld {
        source: true,
        ..Default::default()
    };
    for x in 0..5 {
        world.wires.insert([x, 0, 0], 0);
    }
    let orientation = rs::Orientation::of(Up, East, rs::SideBias::Right).unwrap();
    evaluator.update_power(&mut world, [0, 0, 0], orientation, true);
    for x in 0..5 {
        assert_eq!(world.wires[&[x, 0, 0]], 15 - x as u8);
    }
    assert_eq!(world.writes.iter().filter(|entry| entry.2).count(), 1);
    world.source = false;
    evaluator.update_power(&mut world, [0, 0, 0], orientation, false);
    assert!(world.wires.values().all(|&power| power == 0));
    assert!(!world.notifications.is_empty());
}

#[test]
fn alternate_current_propagates_in_all_orders() {
    let forward = West;
    let origin = [0, 0, 0];
    for order in ac::UpdateOrder::ALL {
        let mut world = DustWorld {
            source: true,
            ..Default::default()
        };
        world.wires.insert(origin, 0);
        world.blocks.extend(order.neighbors(origin, forward));
        let mut handler = ac::WireHandler::new(order);
        handler.on_wire_added(&mut world, origin);
        assert_eq!(world.wires[&origin], 15);
        assert_eq!(world.notifications, order.neighbors(origin, forward));
        assert_eq!(world.writes, [(origin, 15, true)]);
        for x in 1..5 {
            world.wires.insert([x, 0, 0], 0);
            handler.on_wire_added(&mut world, [x, 0, 0]);
        }
        for x in 0..5 {
            assert_eq!(world.wires[&[x, 0, 0]], 15 - x as u8);
        }
        world.source = false;
        handler.on_wire_updated(&mut world, origin, None);
        assert!(world.wires.values().all(|&power| power == 0), "{order:?}");
        world.source = true;
        handler.on_wire_updated(&mut world, origin, None);
        assert_eq!(world.wires[&[4, 0, 0]], 11);
        let old = world.wires.remove(&[1, 0, 0]).unwrap();
        handler.on_wire_removed(&mut world, [1, 0, 0], old);
        assert_eq!(world.wires[&[0, 0, 0]], 15);
        assert_eq!(world.wires[&[2, 0, 0]], 0);
        assert_eq!(world.wires[&[4, 0, 0]], 0);
    }
    assert_eq!(
        ac::UpdateOrder::VerticalFirstInward.neighbors(origin, West)[0],
        [0, -2, 0]
    );
    assert_eq!(
        ac::UpdateOrder::HorizontalFirstOutward.neighbors(origin, West)[6],
        [-1, 0, -1]
    );
}

struct LineLight {
    levels: [u8; 4],
    source: bool,
}

impl light::LightGraph for LineLight {
    fn level(&self, node: i64) -> i32 {
        i32::from(self.levels[node as usize])
    }
    fn set_level(&mut self, node: i64, level: u8) {
        self.levels[node as usize] = level;
    }
    fn computed_level(&self, node: i64, parent: i64, known: u8) -> i32 {
        let mut best = if node == 0 && self.source {
            0
        } else {
            i32::from(known)
        };
        for adjacent in [node - 1, node + 1] {
            if (0..4).contains(&adjacent) && adjacent != parent {
                best = best.min(self.level(adjacent) + 1);
            }
        }
        best
    }
    fn level_from_neighbor(&self, _: i64, _: i64, level: u8) -> i32 {
        i32::from(level) + 1
    }
    fn check_neighbors_after_update(
        &mut self,
        queue: &mut light::DynamicGraphMinFixedPoint,
        node: i64,
        level: u8,
        decrease: bool,
    ) {
        for neighbor in [node - 1, node + 1] {
            if (0..4).contains(&neighbor) {
                queue.check_neighbor(self, node, neighbor, level, decrease);
            }
        }
    }
}

#[test]
fn light_graph_runs_to_fixed_point_with_invalidation() {
    let mut queue = light::DynamicGraphMinFixedPoint::new(16);
    let mut graph = LineLight {
        levels: [15; 4],
        source: true,
    };
    queue.check_node(&graph, 0);
    assert_eq!(queue.run_updates(&mut graph, 1), 0);
    assert!(queue.has_work());
    assert_eq!(queue.run_updates(&mut graph, 8), 5);
    assert_eq!(graph.levels, [0, 1, 2, 3]);
    graph.source = false;
    queue.check_node(&graph, 0);
    queue.run_updates(&mut graph, 64);
    assert_eq!(graph.levels, [15; 4]);
    assert_eq!(queue.queue_size(), 0);

    let mut spatial = light::SpatialLongSet::default();
    for pos in [3, 0, 4, 5, 2] {
        assert!(!spatial.add(pos));
    }
    assert!(spatial.add(3));
    assert!(spatial.remove(2));
    assert_eq!(
        std::iter::from_fn(|| spatial.pop_first()).collect::<Vec<_>>(),
        [0, 3, 4, 5]
    );
}

#[test]
fn sky_sources_and_copy_on_write_section_publication() {
    let mut sources = light::ChunkSkyLightSources::new(-64);
    let mut solid = HashSet::from([[0, 5, 0], [0, 3, 0]]);
    sources.fill_from([0, 0], 16, |_, below| solid.contains(&below));
    assert_eq!(sources.highest_lowest_source_y(), 6);
    assert_eq!(sources.lowest_source_y(1, 0), i32::MIN);
    solid.remove(&[0, 5, 0]);
    assert!(sources.update([0, 5, 0], |_, below| solid.contains(&below)));
    assert_eq!(sources.lowest_source_y(0, 0), 4);
    solid.insert([0, 8, 0]);
    assert!(sources.update([0, 8, 0], |_, below| solid.contains(&below)));
    assert_eq!(sources.lowest_source_y(0, 0), 9);

    let mut data = light::BlockLightSectionStorage::storage();
    data.update_section_status([0, 0, 0], false);
    data.reconcile();
    data.publish(|_, _| {});
    let snapshot = data.snapshot();
    assert_eq!(data.section_type([1, 1, 1]), light::SectionType::LightOnly);
    assert!(data.set_stored_level([0, 0, 0], 13));
    data.publish(|_, _| {});
    assert_eq!(snapshot.get([0, 0, 0]).unwrap().get([0, 0, 0]), 0);
    assert_eq!(
        light::BlockLightSectionStorage::light_value(&data, [0, 0, 0]),
        13
    );
    data.retain_data([0, 0], true);
    data.update_section_status([0, 0, 0], true);
    data.reconcile();
    data.publish(|_, _| {});
    assert_eq!(
        light::BlockLightSectionStorage::light_value(&data, [0, 0, 0]),
        0
    );
    assert_eq!(data.data_layer([0, 0, 0]).unwrap().get([0, 0, 0]), 13);
}

#[derive(Default)]
struct RouteWorld {
    cells: HashMap<BlockPos, path::PathType>,
}

impl path::PathfindingWorld for RouteWorld {
    fn path_type_from_loaded_state(&self, pos: BlockPos) -> Option<path::PathType> {
        Some(
            self.cells
                .get(&pos)
                .copied()
                .unwrap_or(path::PathType::Open),
        )
    }
    fn fluid(&self, pos: BlockPos) -> path::PathFluid {
        if self.cells.get(&pos) == Some(&path::PathType::Water) {
            path::PathFluid::Water
        } else {
            path::PathFluid::Empty
        }
    }
    fn is_air(&self, pos: BlockPos) -> bool {
        !self.cells.contains_key(&pos)
    }
    fn is_water_block(&self, pos: BlockPos) -> bool {
        self.fluid(pos) == path::PathFluid::Water
    }
    fn is_pathfindable(&self, pos: BlockPos, mode: path::PathComputationType) -> bool {
        mode == path::PathComputationType::Water && self.is_water_block(pos)
    }
    fn min_y(&self) -> i32 {
        -64
    }
    fn sea_level(&self) -> i32 {
        63
    }
}

#[test]
fn path_and_evaluator_costs() {
    let mut path = path::Path::new(
        vec![
            path::PathNode::new([0, 0, 0]),
            path::PathNode::new([1, 1, 1]),
        ],
        [2, 3, 4],
        true,
    );
    assert_eq!(path.distance_to_target, 6.0);
    assert_eq!(
        path.entity_position_at(1, 1.0),
        Some(Vec3::new(2.0, 1.0, 2.0))
    );
    path.advance();
    path.debug_data = Some(std::sync::Arc::new(path::PathDebugData {
        targets: vec![path::Target::new([2, 3, 4])],
        ..Default::default()
    }));
    let mut wire = Vec::new();
    path.write_debug(&mut wire).unwrap();
    let decoded = path::Path::read_debug(&mut wire.as_slice()).unwrap();
    assert!(path.same_as(&decoded));
    assert_eq!(decoded.next_node_index, 1);
    let mut copy = path.copy();
    copy.replace_node(
        1,
        crate::world_subsystems::pathfinder::PathNode::new([2, 2, 2]),
    );
    assert_eq!(path.end_node().unwrap().pos, [2, 2, 2]);
    copy.advance();
    assert_eq!(path.next_node_index, 1);

    let mut cache = path::PathTypeCache::default();
    assert_eq!(
        cache.get_or_compute([0; 3], |_| path::PathType::Rail),
        path::PathType::Rail
    );
    assert_eq!(
        cache.get_or_compute([0; 3], |_| unreachable!()),
        path::PathType::Rail
    );
    cache.invalidate([0; 3]);
    assert_eq!(
        cache.get_or_compute([0; 3], |_| path::PathType::Open),
        path::PathType::Open
    );

    // These two packed coordinates have the same Canvas cache slot.
    let (base, collision) = ([0; 3], [0, 0, 8003]);
    cache.get_or_compute(base, |_| path::PathType::Open);
    cache.get_or_compute(collision, |_| path::PathType::Rail);
    assert_eq!(
        cache.get_or_compute(base, |_| path::PathType::Fire),
        path::PathType::Fire
    );
    cache.get_or_compute(collision, |_| path::PathType::Rail);
    cache.invalidate(base);
    assert_eq!(
        cache.get_or_compute(collision, |_| panic!("collision was invalidated")),
        path::PathType::Rail
    );

    let mut world = RouteWorld::default();
    let mut mob = path::MobPathTypes::default();
    let mut fly = path::FlyNodeEvaluator::default();
    let all = fly.neighbors(
        &mut path::PathfindingContext {
            world: &world,
            cache: None,
            mob_position: [0; 3],
        },
        &mob,
        [0; 3],
    );
    assert_eq!(all.len(), 26);
    fly.prepare();
    world.cells.insert([1, 0, 0], path::PathType::Blocked);
    let restricted = fly.neighbors(
        &mut path::PathfindingContext {
            world: &world,
            cache: None,
            mob_position: [0; 3],
        },
        &mob,
        [0; 3],
    );
    assert!(restricted.iter().all(|node| node.pos[0] != 1));

    world.cells.insert([0, 0, 0], path::PathType::Water);
    let mut swim = path::SwimNodeEvaluator::new(true);
    assert_eq!(
        swim.accepted_node(&world, &mob, [0, 0, 0])
            .unwrap()
            .cost_malus,
        8.0
    );
    assert_eq!(
        swim.accepted_node(&world, &mob, [0, 1, 0])
            .unwrap()
            .cost_malus,
        12.0
    );

    let mut amphibious = path::AmphibiousNodeEvaluator::new(true);
    amphibious.prepare(&mut mob);
    assert_eq!(mob.get(path::PathType::Water), 0.0);
    assert_eq!(mob.get(path::PathType::Walkable), 6.0);
    let mut context = path::PathfindingContext {
        world: &world,
        cache: None,
        mob_position: [0; 3],
    };
    assert_eq!(
        path::AmphibiousNodeEvaluator::path_type(&mut context, [0; 3]),
        path::PathType::WaterBorder
    );
    let neighbors = amphibious.neighbors(
        &mut context,
        &mob,
        path::PathNode::new([0; 3]),
        1.0,
        0.0,
        Vec::new(),
        |request| {
            (request.direction == Direction::Down).then_some(path::PathNode {
                pos: request.position,
                path_type: path::PathType::Water,
                ..Default::default()
            })
        },
    );
    assert_eq!(neighbors[0].cost_malus, 1.0);
    amphibious.done(&mut mob);
    assert_eq!(mob.get(path::PathType::WaterBorder), 8.0);
}

struct NoEntities;
impl events::EntityPositions for NoEntities {
    fn resolve(&self, _: events::EntityReference) -> Option<events::ResolvedEntity> {
        None
    }
}

#[test]
fn event_registry_defers_mutations_across_nested_delivery() {
    let mut registry = events::EuclideanGameEventListenerRegistry::new(0, |_| {});
    let listener = |id, x, delivery| events::Listener {
        id,
        source: events::PositionSource::Block(events::BlockPositionSource([x, 0, 0])),
        radius: 8,
        delivery,
    };
    registry.register(listener(1, 0, events::DeliveryMode::Immediate));
    registry.register(listener(2, 4, events::DeliveryMode::ByDistance));
    registry.register(listener(3, 2, events::DeliveryMode::ByDistance));
    registry.register(listener(4, 1, events::DeliveryMode::Immediate));
    let mut order = Vec::new();
    registry.dispatch(&NoEntities, Vec3::ZERO, |registry, visited, _| {
        order.push(visited.id);
        if visited.id == 1 {
            registry.unregister(4);
            registry.register(listener(5, 3, events::DeliveryMode::Immediate));
            let mut nested = Vec::new();
            registry.visit_in_range(&NoEntities, Vec3::ZERO, |_, listener, _| {
                nested.push(listener.id)
            });
            assert_eq!(nested, [1, 2, 3]);
        }
    });
    assert_eq!(order, [1, 3, 2]);
    order.clear();
    registry.dispatch(&NoEntities, Vec3::ZERO, |_, listener, _| {
        order.push(listener.id)
    });
    assert_eq!(order, [1, 5, 3, 2]);
    let source = listener(7, -21, events::DeliveryMode::Immediate).source;
    assert_eq!(
        events::PositionSource::decode(&source.encode().unwrap()).unwrap(),
        source
    );
}

#[derive(Default)]
struct Functions(Vec<String>);

impl timers::FunctionContext for Functions {
    fn execute_function(&mut self, id: &str) {
        self.0.push(id.to_owned());
    }
    fn functions_in_tag(&self, id: &str) -> Vec<String> {
        assert_eq!(id, "test:tag");
        vec!["test:one".into(), "test:two".into()]
    }
}

#[test]
fn timer_queue_orders_and_round_trips_nbt() {
    let mut queue = timers::TimerQueue::default();
    let function =
        |id: &str| timers::ScheduledCallback::Function(timers::FunctionCallback(id.into()));
    queue.schedule("b", 5, function("test:second"));
    queue.schedule("a", 5, function("test:third"));
    queue.schedule("first", 3, function("test:first"));
    queue.schedule(
        "tag",
        5,
        timers::ScheduledCallback::FunctionTag(timers::FunctionTagCallback("test:tag".into())),
    );
    assert!(!queue.schedule("b", 5, function("test:duplicate")));
    queue.schedule("remove", 5, function("test:removed"));
    assert_eq!(queue.remove("remove"), 1);
    let saved = (timers::TimerQueue::TYPE.encode)(&queue).unwrap();
    let bytes = nbt::write_file(&saved).unwrap();
    let mut queue =
        (timers::TimerQueue::TYPE.decode)(&nbt::read_file(&bytes, nbt::Limits::default()).unwrap())
            .unwrap();
    assert_eq!((timers::TimerQueue::TYPE.encode)(&queue).unwrap(), saved);
    let mut context = Functions::default();
    queue.tick(&mut context, 3);
    queue.tick(&mut context, 5);
    assert_eq!(
        context.0,
        [
            "test:first",
            "test:second",
            "test:third",
            "test:one",
            "test:two"
        ]
    );
    assert!(queue.ids().next().is_none());
    queue.schedule("overdue", 6, function("test:overdue"));
    queue.tick(&mut context, 7);
    assert!(!queue.schedule("overdue", 6, function("test:duplicate")));
}

#[derive(Default)]
struct TeleportEntity(Vec<&'static str>);

impl portal::TeleportedEntity for TeleportEntity {
    fn position(&self) -> Vec3 {
        Vec3::new(-0.5, 10.5, 0.5)
    }
    fn is_player(&self) -> bool {
        true
    }
    fn play_portal_sound(&mut self) {
        self.0.push("sound");
    }
    fn place_portal_ticket(&mut self, pos: BlockPos) {
        assert_eq!(pos, [-1, 10, 0]);
        self.0.push("ticket");
    }
}

#[test]
fn teleport_transition_preserves_state_and_runs_ordered_actions() {
    let post = portal::PostTeleportTransition::play_portal_sound()
        .then(portal::PostTeleportTransition::place_portal_ticket());
    let transition = portal::TeleportTransition::shared_spawn(
        "overworld",
        [0, 10, 0],
        10.0,
        9.0,
        true,
        |_, _| [-1, 10, 0],
        post,
    )
    .transition_as_passenger()
    .with_rotation(5.0, 6.0)
    .with_relatives(portal::Relatives::DELTA_Y)
    .with_cause(portal::TeleportCause::NetherPortal);
    assert_eq!(transition.position, Vec3::new(-0.5, 10.0, 0.5));
    assert!(transition.missing_respawn_block && transition.as_passenger);
    assert_eq!(transition.yaw, 5.0);
    assert_eq!(transition.relatives.bits(), 64);
    let mut entity = TeleportEntity::default();
    transition.post.run(&mut entity);
    assert_eq!(entity.0, ["sound", "ticket"]);
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn registry_backed_map_and_position_source_codecs() {
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
    let frame = saveddata::MapDecorationType {
        asset_id: "minecraft:frame".into(),
        show_on_item_frame: true,
        track_count: true,
    };
    let nbt = saveddata::MapDecorationType::encode_holder("frame", &registry).unwrap();
    assert_eq!(
        saveddata::MapDecorationType::decode_holder(&nbt, &registry).unwrap(),
        frame.asset_id
    );
    let mut wire = Vec::new();
    saveddata::MapDecorationType::write_holder("mansion", &registry, &mut wire).unwrap();
    assert_eq!(
        saveddata::MapDecorationType::read_holder(&mut wire.as_slice(), &registry).unwrap(),
        "minecraft:mansion"
    );

    let source = events::PositionSource::Block(events::BlockPositionSource([-23, -64, -6789]));
    let mut wire = Vec::new();
    source.write(&registry, &mut wire).unwrap();
    assert_eq!(
        events::PositionSource::read(&mut wire.as_slice(), &registry).unwrap(),
        source
    );
    let entity = events::PositionSource::Entity(events::EntityPositionSource {
        entity: events::EntityReference::Id(128),
        y_offset: 0.33,
    });
    wire.clear();
    entity.write(&registry, &mut wire).unwrap();
    assert_eq!(
        events::PositionSource::read(&mut wire.as_slice(), &registry).unwrap(),
        entity
    );
    let entity = events::PositionSource::Entity(events::EntityPositionSource {
        entity: events::EntityReference::Uuid([1, -2, 3, -4]),
        y_offset: 0.33,
    });
    assert_eq!(
        events::PositionSource::decode(&entity.encode().unwrap()).unwrap(),
        entity
    );
}
