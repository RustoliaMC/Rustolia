//! Owner-local adapter for network evaluators. Both share the circuit queue,
//! guarded writes, shape updates and plugin events.
use super::*;
use crate::paper_config_runtime::{
    Node as ConfigNode,
    configuration::{CONFIG_DIR, WORLD_CONFIG_FILE, WORLD_DEFAULTS_FILE},
    tree::ConfigurationLoader,
};
use crate::phys::Direction;
use crate::redstone::offset;
use crate::world_subsystems::alternate_current::{
    LevelHelper, Node, WireChange, WireHandler, WireLevel, WireShapeUpdate,
};
use crate::world_subsystems::redstone::{
    ExperimentalRedstoneWireEvaluator, Orientation, RedstoneWireEvaluator, SideBias, WireWorld,
};

pub(super) fn startup(directory: &Path) -> RedstoneImplementation {
    fn read(path: &Path) -> Option<ConfigNode> {
        match ConfigurationLoader::default().load(path) {
            Ok(node) => node,
            Err(error) => {
                eprintln!("Could not read redstone configuration: {error}");
                None
            }
        }
    }

    // Generated dimension saves are nested under the server directory.
    // Resolve the nearest server defaults and then the dimension override.
    let defaults = directory
        .ancestors()
        .find_map(|root| read(&root.join(CONFIG_DIR).join(WORLD_DEFAULTS_FILE)));
    let world = read(&directory.join(WORLD_CONFIG_FILE));
    let setting = |key| {
        [world.as_ref(), defaults.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|node| node.get(&["misc", key]).or_else(|| node.get(&[key])))
    };
    let value = |key| setting(key).and_then(ConfigNode::as_str);
    if value("redstone-implementation").is_some_and(|name| {
        name.eq_ignore_ascii_case("alternate_current")
            || name.eq_ignore_ascii_case("alternate-current")
    }) {
        RedstoneImplementation::AlternateCurrent(
            value("alternate-current-update-order")
                .and_then(UpdateOrder::by_id)
                .unwrap_or_default(),
        )
    } else if value("redstone-implementation").is_some_and(|v| v.eq_ignore_ascii_case("eigencraft"))
    {
        // Canvas selects Turbo before the feature check. Keep its existing
        // default-strength path separate from the experimental network.
        RedstoneImplementation::Eigencraft
    } else if setting("redstone-experiments").and_then(ConfigNode::as_bool) == Some(true)
        || setting("enabled_features")
            .and_then(ConfigNode::as_list)
            .is_some_and(|flags| {
                flags
                    .iter()
                    .filter_map(ConfigNode::as_str)
                    .any(features::experimental)
            })
    {
        RedstoneImplementation::Experimental
    } else {
        RedstoneImplementation::Vanilla
    }
}

pub(super) enum BlockChange {
    State(Pos, Option<u32>, u32),
    Output(Pos),
}

impl Simulation {
    pub(super) fn wire_power(&self, id: u32) -> Option<u8> {
        let state = self.registry.block_state(id)?;
        if kind(&state.name) != Kind::Wire {
            return None;
        }
        Some(
            state
                .pairs()
                .find_map(|(key, value)| (key == "power").then(|| value.parse::<u8>().unwrap()))
                .expect("wire power")
                .min(15),
        )
    }
}

pub(super) fn apply(
    sim: &Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    actions: &[Action],
    player: Option<i32>,
    contact: Option<(&mobs::Simulation, &crate::play::PlateEntity)>,
    implementation: RedstoneImplementation,
) -> io::Result<bool> {
    let Some(owner) = sim.owner.upgrade() else {
        return Ok(false);
    };
    let mut level = LiveLevel {
        sim,
        chunks,
        ground,
        owner: &owner,
        ownership: RefCell::default(),
        pinned: RefCell::default(),
        order: match implementation {
            RedstoneImplementation::AlternateCurrent(order) => order,
            _ => UpdateOrder::HorizontalFirstOutward,
        },
        experimental: implementation == RedstoneImplementation::Experimental,
        air: sim.registry.default_block_state("minecraft:air").unwrap(),
        conductor: sim.registry.default_block_state("minecraft:stone").unwrap(),
        neighbors: Vec::new(),
        shapes: HashSet::new(),
        error: None,
    };
    let mut veto = false;
    for &action in actions {
        let mut skip = false;
        match action {
            Action::Changed(pos, old) => {
                if let Some(id) = level.read(pos) {
                    let previous = old.and_then(|id| sim.wire_power(id));
                    let current = sim.wire_power(id);
                    level.changed(BlockChange::State(pos, old, id), true);
                    // Dust placement and removal already notify their surroundings.
                    // Keep the ordinary block lifecycle for replacement by other blocks.
                    skip = current.is_some() && (previous.is_some() || old == Some(level.air))
                        || previous.is_some() && id == level.air;
                }
            }
            Action::Recheck(pos) if level.node(pos).wire_power.is_some() => {
                level.update(WireChange::Updated {
                    pos,
                    orientation: None,
                });
                skip = true;
            }
            _ => {}
        }
        level.drain(player, contact)?;
        let mut changes = Vec::new();
        if !skip {
            veto |= sim.apply_batch(
                level.chunks,
                ground,
                &[action],
                player,
                contact,
                Some(&mut changes),
            )?;
        }
        match action {
            Action::TrappedChest(pos)
            | Action::SongChanged(pos)
            | Action::SensorNotify(pos)
            | Action::PistonNotify(pos, _)
            | Action::Resume(pos) => changes.push(BlockChange::Output(pos)),
            _ => {}
        }
        for change in changes {
            level.changed(change, false);
        }
        level.drain(player, contact)?;
    }
    Ok(veto)
}

struct LiveLevel<'a> {
    sim: &'a Simulation,
    chunks: &'a mut Chunks,
    ground: &'a ground::Ground,
    owner: &'a TickWorld,
    ownership: RefCell<HashMap<ChunkPos, bool>>,
    pinned: RefCell<HashSet<(ChunkPos, Pos)>>,
    order: UpdateOrder,
    experimental: bool,
    air: u32,
    conductor: u32,
    neighbors: Vec<Action>,
    shapes: HashSet<Pos>,
    error: Option<io::Error>,
}

impl LiveLevel<'_> {
    fn loaded(&self, key: ChunkPos) -> Option<&Loaded> {
        self.chunks.get(&key).filter(|loaded| {
            loaded.editable
                && self.sim.allows_chunk(loaded)
                && *self
                    .ownership
                    .borrow_mut()
                    .entry(key)
                    .or_insert_with(|| self.owner.owns(key))
        })
    }

    fn read(&self, pos: Pos) -> Option<u32> {
        if !self.sim.dimension.build_range().contains(&pos[1]) {
            return Some(self.air);
        }
        let loaded = self.loaded(chunk(pos))?;
        let id = self.sim.read(self.chunks, pos)?;
        // A virtual wire must not transmit through a pending publication.
        // Recheck its actual state when the writer releases the column.
        if loaded.writing.strong_count() != 0 && self.sim.wire_power(id).is_some() {
            self.pinned.borrow_mut().insert((chunk(pos), pos));
            return None;
        }
        Some(id)
    }

    fn writable(&mut self, pos: Pos) -> bool {
        let key = chunk(pos);
        let Some(loaded) = self.loaded(key) else {
            return false;
        };
        if loaded.writing.strong_count() == 0 {
            return self.error.is_none();
        }
        let deferred = &mut self.chunks.get_mut(&key).unwrap().circuit.deferred;
        if !deferred.contains(&pos) {
            deferred.push(pos);
        }
        false
    }

    fn refresh_shape(&mut self, pos: Pos) {
        let Some(id) = self
            .read(pos)
            .filter(|&id| self.sim.wire_power(id).is_some())
        else {
            return;
        };
        let next = self
            .sim
            .signals(&|p| self.read(p), &self.sim.preview(self.chunks))
            .shape(pos, id, false, false);
        if id != next && self.write(pos, next) {
            self.queue_shape(pos);
        }
    }

    fn changed(&mut self, change: BlockChange, external: bool) {
        let pos = match change {
            BlockChange::State(pos, old, id) => {
                let old_power = old.and_then(|id| self.sim.wire_power(id));
                let new_power = self.sim.wire_power(id);
                match (old_power, new_power) {
                    (None, Some(_)) => self.update(WireChange::Added(pos)),
                    (Some(previous_power), None) => {
                        self.update(WireChange::Removed {
                            pos,
                            previous_power,
                        });
                    }
                    (Some(_), Some(_)) if external && old != Some(id) => {
                        self.update(WireChange::Updated {
                            pos,
                            orientation: None,
                        });
                        self.queue_shape(pos);
                        for neighbor in self.order.neighbors(pos, Direction::West) {
                            self.update_neighbor(neighbor, pos);
                        }
                    }
                    (Some(_), Some(_)) if !external => return,
                    _ if !external
                        && ![old, Some(id)].into_iter().flatten().any(|id| {
                            self.sim
                                .registry
                                .block_metadata(id)
                                .is_some_and(|meta| meta.signal_source || meta.redstone_conductor)
                        }) =>
                    {
                        return;
                    }
                    _ => {}
                }
                pos
            }
            BlockChange::Output(pos) => pos,
        };
        // Inputs include strong power relayed through one conductor.
        // The same neighborhood covers the ascending and descending arms.
        for wire in self.order.neighbors(pos, Direction::West) {
            if self.node(wire).wire_power.is_some() {
                self.update(WireChange::Updated {
                    pos: wire,
                    orientation: self.experimental.then(|| orientation_from(pos, wire)),
                });
            }
        }
    }

    fn update(&mut self, change: WireChange) {
        if self.sim.limit == 0 || self.error.is_some() {
            return;
        }
        if self.experimental {
            self.experimental_update(change);
            return;
        }
        let mut handler = WireHandler::new(self.order);
        match change {
            WireChange::Updated { pos, orientation } => {
                self.refresh_shape(pos);
                handler.on_wire_updated(self, pos, orientation);
            }
            WireChange::Added(pos) => {
                self.refresh_shape(pos);
                handler.on_wire_added(self, pos);
                self.queue_shape(pos);
            }
            WireChange::Removed {
                pos,
                previous_power,
            } => {
                handler.on_wire_removed(self, pos, previous_power);
                self.queue_shape(pos);
            }
        }
    }

    fn experimental_update(&mut self, change: WireChange) {
        let (pos, orientation, added) = match change {
            WireChange::Added(pos) => (pos, None, true),
            WireChange::Removed { pos, .. } => (pos, None, false),
            WireChange::Updated { pos, orientation } => (pos, orientation, false),
        };
        if self.node(pos).wire_power.is_some() {
            if !self.can_survive(pos) {
                self.break_wire(pos);
            } else {
                self.refresh_shape(pos);
            }
        }
        if self.wire_power(pos).is_none() {
            // A removed root is absent from the evaluator's changed map.
            // Its former receivers still need the removal notification.
            for neighbor in self.order.neighbors(pos, Direction::West) {
                self.update_neighbor(neighbor, pos);
            }
        }
        if added || matches!(change, WireChange::Removed { .. }) {
            self.queue_shape(pos);
        }
        ExperimentalRedstoneWireEvaluator::default().update_power(
            self,
            pos,
            orientation.unwrap_or_else(|| orientation_from(pos, pos)),
            added,
        );
    }

    fn queue_shape(&mut self, source: Pos) {
        if self.shapes.insert(source) {
            self.neighbors.push(Action::Shape(source));
        }
    }

    fn drain(
        &mut self,
        player: Option<i32>,
        contact: Option<(&mobs::Simulation, &crate::play::PlateEntity)>,
    ) -> io::Result<()> {
        let mut waves = 0;
        loop {
            for (key, pos) in self.pinned.get_mut().drain() {
                if let Some(loaded) = self.chunks.get_mut(&key)
                    && !loaded.circuit.deferred.contains(&pos)
                {
                    loaded.circuit.deferred.push(pos);
                }
            }
            if let Some(error) = self.error.take() {
                return Err(error);
            }
            if self.neighbors.is_empty() || waves == self.sim.limit {
                self.neighbors.clear();
                self.shapes.clear();
                return Ok(());
            }
            waves += 1;
            let actions = std::mem::take(&mut self.neighbors);
            self.shapes.clear();
            let mut changes = Vec::new();
            self.sim.apply_batch(
                self.chunks,
                self.ground,
                &actions,
                player,
                contact,
                Some(&mut changes),
            )?;
            for change in changes {
                self.changed(change, false);
            }
        }
    }

    fn signal(&self, source: Pos, toward_source: Direction, direct: bool) -> u8 {
        let Some(id) = self.read(source) else {
            return 0;
        };
        let reverse = toward_source.opposite() as usize;
        let target = offset(source, reverse);
        // Isolate this source in the live evaluator. For a strong query,
        // the stone relay makes best() take the direct-signal input path.
        let probe = if direct {
            offset(target, reverse)
        } else {
            target
        };
        let read = |pos| {
            Some(if pos == source {
                id
            } else if direct && pos == target {
                self.conductor
            } else {
                self.air
            })
        };
        self.sim
            .signals(&read, &self.sim.preview(self.chunks))
            .best(probe, false)
    }

    fn write(&mut self, pos: Pos, id: u32) -> bool {
        if !self.writable(pos) || self.read(pos) == Some(id) {
            return false;
        }
        match self
            .sim
            .write(self.chunks.get_mut(&chunk(pos)).unwrap(), pos, id)
        {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    fn drop_wire(&mut self, pos: Pos) -> io::Result<()> {
        let drops = if self
            .sim
            .time
            .as_ref()
            .is_none_or(|time| time.rules().block_drops)
        {
            self.ground.prepare(
                self.chunks,
                ground::Source::Block(pos),
                vec![Item::new("redstone", 1)?],
            )?
        } else {
            Vec::new()
        };
        if self.write(pos, self.air) {
            self.ground.publish(drops);
            self.queue_shape(pos);
        }
        Ok(())
    }
}

impl WireLevel for LiveLevel<'_> {
    fn node(&self, pos: Pos) -> Node {
        let Some(id) = self.read(pos) else {
            return Node::air(pos);
        };
        let Some(meta) = self.sim.registry.block_metadata(id) else {
            return Node::air(pos);
        };
        Node {
            pos,
            wire_power: self.sim.wire_power(id),
            conductor: meta.redstone_conductor,
            signal_source: meta.signal_source,
            air: meta.is_air,
        }
    }

    fn can_survive(&self, pos: Pos) -> bool {
        let Some(state) = self
            .read(pos)
            .and_then(|id| self.sim.registry.block_state(id))
        else {
            return false;
        };
        // An unavailable support is unknown until its owner can read it.
        self.sim
            .signals(&|p| self.read(p), &self.sim.preview(self.chunks))
            .supported(pos, state)
            != Some(false)
    }

    fn signals_disabled(&self) -> bool {
        self.sim.signals_disabled()
    }

    fn retained_power(&self, pos: Pos) -> u8 {
        // The seam scan rechecks these cells when the missing column
        // arrives. Until then an unknown direct or relayed input is not zero.
        if self.sim.signals_disabled()
            || [pos[0], pos[2]].iter().all(|v| (2..14).contains(&(v & 15)))
        {
            return 0;
        }
        for d in 2..6 {
            let adjacent = offset(pos, d);
            if self.read(adjacent).is_none() {
                // The pinned wire may already have its target power on
                // release. Retry this side too, even if it sends no update.
                let key = chunk(adjacent);
                if self.loaded(key).is_some() {
                    self.pinned.borrow_mut().insert((key, pos));
                }
                return self.wire_power(pos).unwrap_or(0);
            }
            if self.conductor(adjacent)
                && (2..6).any(|side| self.loaded(chunk(offset(adjacent, side))).is_none())
            {
                return self.wire_power(pos).unwrap_or(0);
            }
        }
        0
    }

    fn wire_update_order(&self) -> Option<UpdateOrder> {
        Some(self.order)
    }

    fn weak_signal(&self, source: Pos, toward_source: Direction) -> u8 {
        self.signal(source, toward_source, false)
    }

    fn direct_signal(&self, source: Pos, toward_source: Direction) -> u8 {
        self.signal(source, toward_source, true)
    }

    fn redstone_event(&mut self, pos: Pos, old: u8, proposed: u8) -> u8 {
        if !self.writable(pos) {
            return old;
        }
        self.sim
            .dispatch(self.chunks, &Batch::default(), pos, old, proposed)
            .clamp(0, 15) as u8
    }

    fn wire_y_bounds(&self) -> std::ops::RangeInclusive<i32> {
        let range = self.sim.dimension.build_range();
        range.start..=range.end - 1
    }

    fn wire_section_available(&self, [x, z]: [i32; 2], section_y: i32) -> bool {
        self.sim.dimension.section_range().contains(&section_y)
            && self
                .loaded(ChunkPos::new(x, z))
                .is_some_and(|loaded| loaded.chunk.read().unwrap().section(section_y).is_some())
    }

    fn set_wire_state(&mut self, pos: Pos, power: u8, update_neighbor_shapes: bool) -> bool {
        self.set_wire_state_with_flags(
            pos,
            power,
            update_neighbor_shapes.then_some(LevelHelper::UPDATE_CLIENTS),
        )
    }

    fn set_wire_state_with_flags(&mut self, pos: Pos, power: u8, shape_flags: Option<u32>) -> bool {
        let Some(state) = self
            .read(pos)
            .filter(|&id| self.sim.wire_power(id).is_some())
            .and_then(|id| self.sim.registry.block_state(id))
        else {
            return false;
        };
        let power = power.to_string();
        let props: Vec<_> = state
            .pairs()
            .map(|(key, value)| {
                (
                    key,
                    if key == "power" {
                        power.as_str()
                    } else {
                        value
                    },
                )
            })
            .collect();
        let id = self
            .sim
            .registry
            .block_state_id(&state.name, &props)
            .unwrap();
        let changed = self.write(pos, id);
        if changed && shape_flags.is_some() {
            self.queue_shape(pos);
        }
        changed
    }

    fn break_wire(&mut self, pos: Pos) {
        self.break_wire_with_flags(pos, LevelHelper::UPDATE_CLIENTS);
    }

    fn break_wire_with_flags(&mut self, pos: Pos, _flags: u32) {
        if self.writable(pos)
            && self.node(pos).wire_power.is_some()
            && let Err(error) = self.drop_wire(pos)
        {
            self.error = Some(error);
        }
    }

    fn update_shape(&mut self, _: Pos, _: Direction, source: Pos, _: u8, _: bool) {
        // The circuit's shape action delivers all six faces in vanilla order.
        self.queue_shape(source);
    }

    fn update_wire_shape(&mut self, update: WireShapeUpdate) {
        if update.recursion_limit != 0 {
            self.update_shape(
                update.pos,
                update.facing,
                update.source,
                update.source_power,
                update.removed,
            );
        }
    }

    fn update_neighbor(&mut self, pos: Pos, source: Pos) {
        if self.sim.debug.neighbors_enabled() {
            self.sim.debug.neighbor(pos);
        }
        let node = self.node(pos);
        if !node.air && node.wire_power.is_none() {
            self.neighbors.push(Action::Neighbor(pos, source));
        }
    }
}

// The front points away from the source. For placement and vertical inputs
// there is no horizontal bias, so use a stable north-facing orientation.
fn orientation_from(source: Pos, wire: Pos) -> Orientation {
    let front = match (wire[0] - source[0], wire[2] - source[2]) {
        (1.., _) => Direction::East,
        (..=-1, _) => Direction::West,
        (_, 1..) => Direction::South,
        _ => Direction::North,
    };
    Orientation::of(Direction::Up, front, SideBias::Left).unwrap()
}

impl WireWorld for LiveLevel<'_> {
    fn wire_power(&self, pos: Pos) -> Option<u8> {
        self.sim.wire_power(self.read(pos)?)
    }

    fn conductor(&self, pos: Pos) -> bool {
        self.node(pos).conductor
    }

    fn direct_signal(&self, pos: Pos) -> u8 {
        self.sim
            .signals(&|p| self.read(p), &self.sim.preview(self.chunks))
            .best(pos, false)
            .max(self.retained_power(pos))
    }

    fn wire_connected(&self, pos: Pos, direction: Direction) -> bool {
        let key = ["down", "up", "north", "south", "west", "east"][direction as usize];
        self.read(pos)
            .and_then(|id| self.sim.registry.block_state(id))
            .is_some_and(|state| {
                state
                    .pairs()
                    .any(|(name, value)| name == key && value != "none")
            })
    }

    fn set_wire_power(&mut self, pos: Pos, power: u8, shapes: bool) {
        self.set_wire_state(pos, power, shapes);
    }

    fn redstone_change(&mut self, pos: Pos, old: u8, proposed: u8) -> u8 {
        self.redstone_event(pos, old, proposed)
    }

    fn debug_orientation(&mut self, pos: Pos, orientation: Orientation) {
        self.sim.debug.orientation(pos, orientation.index());
    }

    fn notify_neighbor(&mut self, pos: Pos, orientation: Option<Orientation>) {
        self.notify_neighbor_from(pos, pos, orientation);
    }

    fn notify_neighbor_from(&mut self, pos: Pos, source: Pos, _: Option<Orientation>) {
        if self.sim.debug.neighbors_enabled() {
            self.sim.debug.neighbor(pos);
        }
        // Dust-to-dust propagation already completed in the two power passes.
        if !self.node(pos).air && self.wire_power(pos).is_none() {
            self.neighbors.push(Action::Neighbor(pos, source));
        }
    }
}
