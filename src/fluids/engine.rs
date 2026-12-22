mod current;
mod post;
use super::*;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
pub use current::{FluidBody, FluidContact};
use std::collections::{HashMap, HashSet, VecDeque};

const DOWN: usize = 0;
const UP: usize = 1;
const NORTH: usize = 2;
const SOUTH: usize = 3;
const WEST: usize = 4;
const EAST: usize = 5;
const HORIZONTAL: [usize; 4] = [NORTH, EAST, SOUTH, WEST];
const UPDATE_ORDER: [usize; 6] = [WEST, EAST, DOWN, UP, NORTH, SOUTH];
const OFFSETS: [Pos; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

fn step(pos: Pos, face: usize) -> Pos {
    std::array::from_fn(|i| pos[i] + OFFSETS[face][i])
}

#[derive(Clone, Copy)]
struct Cell {
    pos: Pos,
    id: u32,
    state: State,
}

// A form handler sees all prior writes in this update, including lava
// that has just flowed into an empty cell. None vetoes only this formation.
pub(crate) type Form<'a> = dyn Fn(FluidChange, &[FluidChange]) -> Option<u32> + 'a;

fn approve(change: FluidChange, _: &[FluidChange]) -> Option<u32> {
    Some(change.new)
}

struct Context<'a, F> {
    form: &'a Form<'a>,
    flow: &'a dyn Fn(Pos, u32) -> bool,
    table: &'a Fluids,
    registry: &'a RegistrySnapshot,
    settings: &'a FluidSettings,
    block: F,
    cache: HashMap<Pos, Option<Cell>>,
    update: FluidUpdate,
    invalid: bool,
}

impl Fluids {
    fn context<'a, F>(
        &'a self,
        registry: &'a RegistrySnapshot,
        settings: &'a FluidSettings,
        pos: Pos,
        block: F,
    ) -> io::Result<Context<'a, F>> {
        if pos[0].unsigned_abs() > 30_000_512
            || pos[2].unsigned_abs() > 30_000_512
            || pos[1].unsigned_abs() > 20_000_000
            || registry.block_states().len() != self.states.len()
        {
            return Err(invalid("invalid fluid tick position or registry"));
        }
        Ok(Context {
            form: &approve,
            flow: &|_, _| true,
            table: self,
            registry,
            settings,
            block,
            cache: HashMap::new(),
            update: FluidUpdate::default(),
            invalid: false,
        })
    }
    /// Run one due fluid tick. The owner passes None for out-of-bounds,
    /// unloaded or protected cells. A stale type simply yields no changes.
    pub fn tick(
        &self,
        registry: &RegistrySnapshot,
        settings: &FluidSettings,
        tick: FluidTick,
        random: &mut impl RandomSource,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<FluidUpdate> {
        self.tick_with_form(
            registry, settings, tick, random, block, &approve, &Some, &|_, _| true,
        )
    }
    pub(crate) fn tick_with_form(
        &self,
        registry: &RegistrySnapshot,
        settings: &FluidSettings,
        tick: FluidTick,
        random: &mut impl RandomSource,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
        form: &Form<'_>,
        level: &dyn Fn(u32) -> Option<u32>,
        flow: &dyn Fn(Pos, u32) -> bool,
    ) -> io::Result<FluidUpdate> {
        // SavedTick filters by horizontal chunk only. Discard stale requests
        // outside the loaded dimension when due, even at extreme saved Y.
        if !self.in_height(tick.pos[1]) {
            return Ok(FluidUpdate::default());
        }
        let mut view = self.context(registry, settings, tick.pos, block)?;
        view.form = form;
        view.flow = flow;
        if let Some(cell) = view.get(tick.pos)
            && let Some(fluid) = cell.state.fluid
            && fluid.kind == tick.kind
        {
            view.tick(cell, fluid, random, level);
        }
        view.finish()
    }
    /// Notify the fluid at an externally edited position and adjacent cells.
    /// The supplied view includes the edit. Apply all returned changes and
    /// tick requests once, without notifying them again.
    pub fn neighbor_update(
        &self,
        registry: &RegistrySnapshot,
        settings: &FluidSettings,
        pos: Pos,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<FluidUpdate> {
        self.neighbor_update_with_form(registry, settings, pos, block, &approve)
    }
    pub(crate) fn neighbor_update_with_form(
        &self,
        registry: &RegistrySnapshot,
        settings: &FluidSettings,
        pos: Pos,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
        form: &Form<'_>,
    ) -> io::Result<FluidUpdate> {
        if !self.in_height(pos[1]) {
            return Ok(FluidUpdate::default());
        }
        let mut view = self.context(registry, settings, pos, block)?;
        view.form = form;
        if view.get(pos).is_some() {
            view.notify(pos, true);
        }
        view.finish()
    }
    /// FluidState.getFlow at one block, before an entity's acceleration is
    /// applied. Missing cells do not contribute to the gradient.
    pub fn flow(
        &self,
        registry: &RegistrySnapshot,
        pos: Pos,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<[f64; 3]> {
        let settings = FluidSettings::default();
        let mut view = self.context(registry, &settings, pos, block)?;
        let flow = view
            .get(pos)
            .and_then(|cell| cell.state.fluid)
            .map_or([0.; 3], |fluid| view.flow(pos, fluid));
        view.finish()?;
        Ok(flow)
    }
}

impl<F: FnMut(i32, i32, i32) -> Option<u32>> Context<'_, F> {
    fn finish(self) -> io::Result<FluidUpdate> {
        if self.invalid {
            Err(invalid("invalid state or excessive fluid updates"))
        } else {
            Ok(self.update)
        }
    }
    fn get(&mut self, pos: Pos) -> Option<Cell> {
        if !self.table.in_height(pos[1]) {
            // Level.getBlockState and getBlockStateIfLoaded return VOID_AIR
            // here. A missing horizontal neighbor inside the range stays None.
            let id = self.table.void_air;
            return Some(Cell {
                pos,
                id,
                state: self.table.states[id as usize],
            });
        }
        if let Some(c) = self.cache.get(&pos) {
            return *c;
        }
        let result = (self.block)(pos[0], pos[1], pos[2]).and_then(|id| {
            let Some(&state) = self.table.states.get(id as usize) else {
                self.invalid = true;
                return None;
            };
            Some(Cell { pos, id, state })
        });
        self.cache.insert(pos, result);
        result
    }
    fn adjacent(&mut self, c: Cell, face: usize) -> Option<Cell> {
        self.get(step(c.pos, face))
    }
    fn pass(&self, a: Cell, b: Cell, face: usize) -> bool {
        self.table
            .passes(a.state.faces[face], b.state.faces[face ^ 1])
    }
    fn maybe(&self, a: Cell, b: Cell, face: usize, kind: FluidKind) -> bool {
        use crate::canvas_runtime::world::block::BlockTags;

        !b.state.source(kind)
            && self
                .table
                .block_tags(b.id)
                .map_or(b.state.flags & 1 != 0, |flags| {
                    flags & BlockTags::CAN_HOLD_ANY_FLUID != 0
                })
            && self.pass(a, b, face)
    }
    fn hole(&mut self, a: Cell, kind: FluidKind) -> bool {
        let Some(b) = self.adjacent(a, DOWN) else {
            return false;
        };
        self.pass(a, b, DOWN)
            && (b.state.same(kind) || b.state.flags & 1 != 0 && b.state.holds(kind.flowing()))
    }
    fn height(&mut self, cell: Cell, f: FluidState) -> f32 {
        if self
            .adjacent(cell, UP)
            .is_some_and(|a| a.state.same(f.kind))
        {
            1.
        } else {
            f.own_height()
        }
    }
    fn replaceable(&mut self, cell: Cell, kind: FluidKind, face: usize) -> bool {
        match cell.state.fluid {
            None => true,
            Some(f) if f.kind.water() => face == DOWN && !kind.water(),
            Some(f) => kind.water() && self.height(cell, f) >= 0.44444445,
        }
    }
    fn liquid(&mut self, cell: Cell, kind: FluidKind) -> Option<FluidState> {
        let mut max = 0;
        let mut sources = 0;
        for face in HORIZONTAL {
            if let Some(b) = self.adjacent(cell, face)
                && let Some(f) = b.state.fluid
                && f.kind.water() == kind.water()
                && self.pass(cell, b, face)
            {
                max = max.max(f.amount);
                sources += u8::from(f.kind.source());
            }
        }
        let convert = if kind.water() {
            self.settings.water_source_conversion
        } else {
            self.settings.lava_source_conversion
        };
        if convert
            && sources >= 2
            && self
                .adjacent(cell, DOWN)
                .is_some_and(|b| b.state.solid() || b.state.source(kind))
        {
            return Some(FluidState {
                kind: kind.still(),
                amount: 8,
                falling: false,
            });
        }
        if self
            .adjacent(cell, UP)
            .is_some_and(|b| b.state.same(kind) && self.pass(cell, b, UP))
        {
            return Some(FluidState {
                kind: kind.flowing(),
                amount: 8,
                falling: true,
            });
        }
        let amount = max.saturating_sub(kind.drop_off(self.settings));
        (amount != 0).then_some(FluidState {
            kind: kind.flowing(),
            amount,
            falling: false,
        })
    }
    // Leaf/Canvas uses a FIFO with the incoming direction in the visited
    // key. No search crosses the loaded view or the fluid-specific radius.
    fn slope(&mut self, origin: Cell, kind: FluidKind, from: usize) -> u16 {
        let mut visited = HashSet::new();
        let mut pending = VecDeque::from([(origin, from, 0u8)]);
        while let Some((cell, back, depth)) = pending.pop_front() {
            if depth != 0 && self.hole(cell, kind) {
                return depth.into();
            }
            if depth >= kind.slope(self.settings) {
                continue;
            }
            for face in HORIZONTAL {
                if face != back
                    && let Some(b) = self.adjacent(cell, face)
                    && b.state.holds(kind.flowing())
                    && self.maybe(cell, b, face, kind)
                    && visited.insert((b.pos, face ^ 1))
                {
                    pending.push_back((b, face ^ 1, depth + 1));
                }
            }
        }
        1000
    }
    fn side_spread(&mut self, cell: Cell, fluid: FluidState) {
        let kind = fluid.kind;
        if !fluid.falling && fluid.amount <= kind.drop_off(self.settings) {
            return;
        }
        let mut low = 1000;
        let mut result = [None; 6];
        for face in HORIZONTAL {
            let Some(b) = self.adjacent(cell, face) else {
                continue;
            };
            if !self.maybe(cell, b, face, kind) {
                continue;
            }
            let Some(f) = self.liquid(b, kind) else {
                continue;
            };
            if !b.state.holds(f.kind) {
                continue;
            }
            let distance = if self.hole(b, kind) {
                0
            } else {
                self.slope(b, kind, face ^ 1)
            };
            if distance < low {
                result.fill(None);
            }
            if distance <= low {
                if self.replaceable(b, f.kind, face) {
                    result[face] = Some(f);
                }
                low = distance;
            }
        }
        // EnumMap iterates in declaration order, unlike Plane.HORIZONTAL.
        for (face, f) in result.into_iter().enumerate() {
            if let Some(f) = f
                && let Some(b) = self.adjacent(cell, face)
            {
                if (self.flow)(b.pos, self.table.block(f).unwrap()) {
                    self.spread_to(b, face, f);
                }
            }
        }
    }
    fn spread(&mut self, cell: Cell, fluid: FluidState) {
        let kind = fluid.kind;
        if let Some(b) = self.adjacent(cell, DOWN)
            && self.maybe(cell, b, DOWN, kind)
            && let Some(f) = self.liquid(b, kind)
            && self.replaceable(b, f.kind, DOWN)
            && b.state.holds(f.kind)
        {
            // A veto precedes LavaFluid's stone formation and also skips
            // the three-neighbour exception for lateral flow.
            if !(self.flow)(b.pos, self.table.block(f).unwrap()) {
                return;
            }
            self.spread_to(b, DOWN, f);
            let sources = HORIZONTAL
                .into_iter()
                .filter(|&face| {
                    self.adjacent(cell, face)
                        .is_some_and(|n| n.state.source(kind))
                })
                .count();
            if sources >= 3 {
                self.side_spread(cell, fluid);
            }
            return;
        }
        if kind.source() && self.adjacent(cell, DOWN).is_some_and(|below| {
            below.state.source(kind) && self.pass(cell, below, DOWN)
        }) {
            return;
        }
        if kind.source() || !self.hole(cell, kind) {
            self.side_spread(cell, fluid);
        }
    }
    fn spread_to(&mut self, cell: Cell, face: usize, fluid: FluidState) {
        // Out-of-height air participates in the spread and slope decisions,
        // but Level.setBlock cannot replace it or schedule a successor.
        if !self.table.in_height(cell.pos[1]) {
            return;
        }
        if face == DOWN && !fluid.kind.water() && cell.state.same(FluidKind::Water) {
            if cell.state.liquid {
                let Some(id) = self.form(cell, self.table.stone) else {
                    return;
                };
                self.write(cell, id);
            }
            self.update.fizz.push(cell.pos);
            return;
        }
        if cell.state.container() {
            if fluid.kind == FluidKind::Water
                && let Some(id) = cell.state.wet
            {
                self.write(cell, id);
                self.schedule(cell.pos, fluid.kind, fluid.kind.delay(self.settings));
            }
            return;
        }
        let meta = self.registry.block_metadata(cell.id).unwrap();
        if meta.has_block_entity {
            return;
        }
        let new = self.table.block(fluid).unwrap();
        if !meta.is_air {
            if fluid.kind.water() {
                if !cell.state.liquid {
                    self.update.washed.push(FluidChange {
                        pos: cell.pos,
                        old: cell.id,
                        new,
                    });
                }
            } else {
                self.update.fizz.push(cell.pos);
            }
        }
        self.write(cell, new);
    }
    // A level edit invalidates all flow decisions based on the proposed state.
    fn change_level(&mut self, cell: Cell, proposed: u32, level: &dyn Fn(u32) -> Option<u32>) -> bool {
        let Some(id) = level(proposed) else {
            return false;
        };
        if id == proposed {
            self.write(cell, id);
            return true;
        }
        if id != cell.id {
            self.change(cell, id);
        }
        if let Some(fluid) = self.table.state(id) {
            self.schedule(cell.pos, fluid.kind, fluid.kind.delay(self.settings));
        }
        false
    }

    fn tick(
        &mut self,
        mut cell: Cell,
        mut fluid: FluidState,
        random: &mut impl RandomSource,
        level: &dyn Fn(u32) -> Option<u32>,
    ) {
        if !fluid.kind.source() {
            let Some(next) = self.liquid(cell, fluid.kind) else {
                self.change_level(cell, self.table.air, level);
                return;
            };
            if next != fluid {
                let mut delay = fluid.kind.delay(self.settings);
                if !fluid.kind.water()
                    && !fluid.falling
                    && !next.falling
                    && self.height(cell, next) > self.height(cell, fluid)
                    && random.next_bounded(4) != 0
                {
                    delay *= 4;
                }
                let id = self.table.block(next).unwrap();
                if !self.change_level(cell, id, level) {
                    return;
                }
                self.schedule(cell.pos, next.kind, delay);
                cell = Cell {
                    pos: cell.pos,
                    id,
                    state: self.table.states[id as usize],
                };
                fluid = next;
            }
        }
        self.spread(cell, fluid);
    }

    fn schedule(&mut self, pos: Pos, kind: FluidKind, delay: i32) {
        if !self
            .update
            .ticks
            .iter()
            .any(|t| t.pos == pos && t.kind == kind)
        {
            self.update.ticks.push(FluidTick::new(pos, kind, delay));
        }
    }
    fn change(&mut self, cell: Cell, id: u32) {
        self.update.changes.push(FluidChange {
            pos: cell.pos,
            old: cell.id,
            new: id,
        });
        self.cache.insert(
            cell.pos,
            Some(Cell {
                pos: cell.pos,
                id,
                state: self.table.states[id as usize],
            }),
        );
    }
    fn write(&mut self, cell: Cell, id: u32) {
        if cell.id == id {
            return;
        }
        self.change(cell, id);
        let new = self.table.states[id as usize];
        // LiquidBlock.onPlace does not run for a level-only change.
        let placed = new.liquid
            && new
                .fluid
                .is_some_and(|f| !cell.state.liquid || !cell.state.same(f.kind));
        self.notify(cell.pos, placed);
    }
    fn form(&self, cell: Cell, new: u32) -> Option<u32> {
        (self.form)(
            FluidChange {
                pos: cell.pos,
                old: cell.id,
                new,
            },
            &self.update.changes,
        )
    }
    fn harden(&mut self, cell: Cell, fluid: FluidState) -> Option<u32> {
        let soil = self
            .adjacent(cell, DOWN)
            .is_some_and(|n| n.id == self.table.soul_soil);
        for face in [UP, NORTH, SOUTH, WEST, EAST] {
            let Some(n) = self.adjacent(cell, face) else {
                continue;
            };
            if n.state.same(FluidKind::Water) {
                return Some(if fluid.kind.source() {
                    self.table.obsidian
                } else {
                    self.table.cobblestone
                });
            }
            if soil && n.id == self.table.blue_ice {
                return Some(self.table.basalt);
            }
        }
        None
    }
    fn notify(&mut self, pos: Pos, placed: bool) {
        let mut pending = VecDeque::new();
        let mut shapes = vec![pos];
        if placed {
            pending.push_back(pos);
        }
        pending.extend(UPDATE_ORDER.map(|face| step(pos, face)));
        while let Some(pos) = pending.pop_front() {
            if self.update.changes.len() > 512 {
                self.invalid = true;
                return;
            }
            let Some(cell) = self.get(pos) else {
                continue;
            };
            let Some(fluid) = cell.state.fluid else {
                continue;
            };
            if !cell.state.liquid && (!placed || pos != shapes[0] || !cell.state.container()) {
                continue;
            }
            if !fluid.kind.water()
                && let Some(id) = self.harden(cell, fluid)
            {
                // LiquidBlock.shouldSpreadLiquid returns false even on veto.
                let Some(id) = self.form(cell, id) else {
                    continue;
                };
                self.change(cell, id);
                self.update.fizz.push(cell.pos);
                pending.extend(UPDATE_ORDER.map(|face| step(pos, face)));
                shapes.push(pos);
                continue;
            }
            let delay = if fluid.kind.water()
                && cell.state.liquid
                && HORIZONTAL.into_iter().any(|face| {
                    self.adjacent(cell, face)
                        .is_some_and(|n| n.state.same(FluidKind::Lava))
                }) {
                self.settings.water_over_lava_delay
            } else {
                fluid.kind.delay(self.settings)
            };
            self.schedule(cell.pos, fluid.kind, delay);
        }
        // Wet solids and BubbleColumnBlock request a water tick through
        // updateShape, after the LiquidBlock neighbor phase. A bubble
        // column is a BucketPickup but not a LiquidBlockContainer.
        for pos in shapes {
            for face in [WEST, EAST, NORTH, SOUTH, DOWN, UP] {
                if let Some(cell) = self.get(step(pos, face))
                    && let Some(fluid) = cell.state.fluid
                    && (cell.state.container()
                        || !cell.state.liquid
                            && self
                                .registry
                                .block_state(cell.id)
                                .is_some_and(|s| s.name == "minecraft:bubble_column"))
                {
                    self.schedule(cell.pos, fluid.kind, fluid.kind.delay(self.settings));
                }
            }
        }
    }
    fn flow(&mut self, pos: Pos, fluid: FluidState) -> [f64; 3] {
        let mut delta = [0.; 3];
        for face in HORIZONTAL {
            let Some(b) = self.get(step(pos, face)) else {
                continue;
            };
            let distance = if let Some(f) = b.state.fluid {
                if !b.state.same(fluid.kind) {
                    continue;
                }
                fluid.own_height() - f.own_height()
            } else if b.state.flags & 4 == 0
                && let Some(f) = self.adjacent(b, DOWN).and_then(|n| n.state.fluid)
                && f.kind.water() == fluid.kind.water()
            {
                fluid.own_height() - (f.own_height() - 0.8888889)
            } else {
                continue;
            };
            for i in [0, 2] {
                delta[i] += f64::from(OFFSETS[face][i]) * f64::from(distance);
            }
        }
        if fluid.falling {
            for face in HORIZONTAL {
                let at = step(pos, face);
                if [at, step(at, UP)].into_iter().any(|p| {
                    self.get(p).is_some_and(|n| {
                        !n.state.same(fluid.kind)
                            && n.state.flags & 8 == 0
                            && self.registry.block_metadata(n.id).unwrap().sturdy_faces
                                & (1 << face)
                                != 0
                    })
                }) {
                    delta = normalize(delta);
                    delta[1] = -6.;
                    break;
                }
            }
        }
        normalize(delta)
    }
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let length = v.into_iter().map(|n| n * n).sum::<f64>().sqrt();
    if length < f64::from(1e-5f32) {
        [0.; 3]
    } else {
        v.map(|n| n / length)
    }
}

#[cfg(test)]
impl Fluids {
    pub(crate) fn spread_fixture() -> (RegistrySnapshot, Self) {
        let registry = crate::registry::terrain_registry(&[
            "minecraft:water", "minecraft:lava", "minecraft:stone",
        ]);
        let open = State {
            fluid: None,
            flags: 1 | 0x1e0,
            wet: None,
            faces: [0; 6],
            liquid: false,
        };
        let source = |kind| State {
            fluid: Some(FluidState { kind, amount: 8, falling: false }),
            liquid: true,
            ..open
        };
        let states = [
            open,
            source(FluidKind::Water),
            source(FluidKind::Lava),
            State { flags: 2, ..open },
        ];
        let tags = crate::canvas_runtime::world::block::BlockTagCache::from_fluid_holding(
            &registry, |id| Some(id != 3),
        );
        let tables = Self {
            block_tags: tags.into(),
            states: states.into(),
            face_count: 1,
            pass: [1].into(),
            dimension: None,
            void_air: 0,
            water: [1; 16],
            lava: [2; 16],
            air: 0,
            stone: 3,
            obsidian: 3,
            basalt: 3,
            cobblestone: 3,
            soul_soil: 3,
            blue_ice: 3,
        };
        (registry, tables)
    }
}

#[test]
fn upper_water_source_does_not_feed_lateral_outlet() -> io::Result<()> {
    let (registry, tables) = Fluids::spread_fixture();
    for below in [tables.water[0], tables.stone] {
        let update = tables.tick(
            &registry,
            &FluidSettings::default(),
            FluidTick::new([0, 64, 0], FluidKind::Water, 0),
            &mut crate::random::LegacyRandomSource::new(0),
            |x, y, z| match [x, y, z] {
                [0, 64, 0] => Some(tables.water[0]),
                [0, 63, 0] => Some(below),
                [1, 64, 0] => Some(tables.air),
                _ => None,
            },
        )?;
        if below == tables.stone {
            assert_eq!(update.changes[0].pos, [1, 64, 0]);
        } else {
            assert!(update.is_empty());
        }
    }
    Ok(())
}
