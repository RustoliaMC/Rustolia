//! The default wire evaluator queues groups of six notifications. Each group
//! yields after a single neighbour so that newly enqueued groups run before
//! the parent's next face. Different top-level calls have independent caps.
use super::*;
mod hooks;
mod rails;
mod shelves;
pub(crate) use shelves::connected_shelves;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Effect {
    Set(Pos, u32),
    Output(Pos, u8),
    Schedule(Pos, u8, i32),
    Sound(Pos, Sound),
    TripwireDetach(Pos, u32),
    Piston(Pos, u32),
    Bell(Pos, usize),
    TrapdoorSound(Pos, u32, bool),
    TrapdoorWater(Pos),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sound {
    pub id: u32,
    pub predicted: bool,
    pub volume: f32,
    pub pitch: f32,
}

fn cue(registry: &RegistrySnapshot, state: &BlockState) -> Sound {
    let on = powered(state);
    let (name, volume, pitch, predicted) = match kind(&state.name) {
        // LeverBlock.useWithoutItem calls pull(..., null). In contrast,
        // ButtonBlock.press supplies the player who predicted the click.
        Kind::Lever => (
            "lever.click".to_owned(),
            0.3,
            if on { 0.6 } else { 0.5 },
            false,
        ),
        Kind::Button(delay) => {
            let material = match state.name.as_str() {
                "minecraft:cherry_button" => "cherry_wood",
                "minecraft:bamboo_button" => "bamboo_wood",
                "minecraft:crimson_button" | "minecraft:warped_button" => "nether_wood",
                _ if delay == 20 => "stone",
                _ => "wooden",
            };
            (
                format!("{material}_button.click_{}", if on { "on" } else { "off" }),
                1.,
                1.,
                on,
            )
        }
        Kind::Plate(plate) => (plate.sound(state), 1., 1., false),
        Kind::Comparator => (
            "comparator.click".to_owned(),
            0.3,
            if comparator::subtract(state) {
                0.55
            } else {
                0.5
            },
            true,
        ),
        Kind::Bulb => (
            format!(
                "copper_bulb.turn_{}",
                if prop(state, "lit") == "true" {
                    "on"
                } else {
                    "off"
                }
            ),
            1.,
            1.,
            false,
        ),
        _ => unreachable!(),
    };
    Sound {
        id: registry
            .id("minecraft:sound_event", &format!("minecraft:block.{name}"))
            .expect("pinned redstone sound"),
        predicted,
        volume,
        pitch,
    }
}

#[derive(Default)]
pub(crate) struct Batch {
    pub states: HashMap<Pos, u32>,
    pub tnt: Vec<Pos>,
    pub outputs: HashMap<Pos, u8>,
    pub resume: bool,
    pub effects: Vec<Effect>,
    // Keep game events in the order in which Java emits them, even if
    // several writes to one block collapse into a single publication.
    pub events: Vec<(Pos, &'static str, bool)>,
    pub veto: bool,
    #[cfg(test)]
    pub(super) notifications: Vec<(Pos, u8)>,
    scheduled: HashSet<Pos>,
    water: HashSet<Pos>,
}

impl Batch {
    fn opening(&mut self, pos: Pos, open: bool, manual: bool) {
        let name = if open {
            "minecraft:block_open"
        } else {
            "minecraft:block_close"
        };
        self.events.push((pos, name, manual));
    }

    fn set(&mut self, pos: Pos, id: u32) {
        self.states.insert(pos, id);
        self.effects.push(Effect::Set(pos, id));
    }

    fn schedule(&mut self, pos: Pos, delay: u8) {
        self.prioritized(pos, delay, 0);
    }

    fn trapdoor_water(&mut self, pos: Pos, state: &BlockState) {
        if trapdoor::wet(state) && self.water.insert(pos) {
            self.effects.push(Effect::TrapdoorWater(pos));
        }
    }

    fn prioritized(&mut self, pos: Pos, delay: u8, priority: i32) {
        if delay > 0 && self.scheduled.insert(pos) {
            self.effects.push(Effect::Schedule(pos, delay, priority));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Use(Pos),
    UseGate(Pos, usize),
    TargetHit(Pos, u8),
    Plate(Pos, u8),
    Detector(Pos, bool),
    Tripwire(Pos, bool),
    PlaceHook(Pos),
    TrappedChest(Pos),
    SongChanged(Pos),
    SensorNotify(Pos),
    ArrowHit(Pos, u8),
    LightningStrike(Pos),
    Resume(Pos),
    Tick(Pos),
    Changed(Pos, Option<u32>),
    PistonNotify(Pos, u32),
    Shape(Pos),
    ObserverFront(Pos, u32),
    ObserverInput(Pos, u32),
    TrapdoorWater(Pos),
    Recheck(Pos),
    Neighbor(Pos, Pos),
    Analog(Pos),
}

// The evaluator inserts the wire, then Direction.values(), into a Java
// HashSet. Seven entries still fit its initial sixteen buckets. Collisions
// within a bucket preserve insertion order, including for negative positions.
fn wire_neighbors(pos: Pos) -> [Pos; 7] {
    let mut around = std::array::from_fn(|i| if i == 0 { pos } else { offset(pos, i - 1) });
    around.sort_by_key(|&[x, y, z]| {
        let h = z
            .wrapping_mul(31)
            .wrapping_add(y)
            .wrapping_mul(31)
            .wrapping_add(x) as u32;
        (h ^ (h >> 16)) & 15
    });
    around
}

const ORDER: [usize; 6] = [4, 5, 0, 1, 2, 3];
const SHAPE_ORDER: [usize; 6] = [4, 5, 2, 3, 0, 1];

pub(crate) type Physics<'a> = dyn Fn(&Batch, Pos, Pos, u32) -> bool + 'a;

pub(crate) type Listener<'a> = dyn FnMut(&Batch, Pos, u8, u8) -> i32 + 'a;

struct Chain<'a> {
    signals: &'a Signals<'a>,
    debug: Option<&'a dyn Fn(Pos)>,
    physics: Option<&'a Physics<'a>>,
    event: &'a mut Listener<'a>,
    writable: &'a mut dyn FnMut(Pos) -> bool,
    limit: i32,
    batch: Batch,
}

impl Signals<'_> {
    #[cfg(test)]
    pub(crate) fn propagate(
        &self,
        actions: &[Action],
        limit: i32,
        event: &mut Listener<'_>,
    ) -> Batch {
        self.propagate_guarded(actions, limit, event, &mut |_| true)
    }

    #[cfg(test)]
    pub(crate) fn propagate_guarded(
        &self,
        actions: &[Action],
        limit: i32,
        event: &mut Listener<'_>,
        writable: &mut dyn FnMut(Pos) -> bool,
    ) -> Batch {
        self.propagate_observed(actions, limit, event, None, None, writable)
    }

    pub(crate) fn propagate_observed(
        &self,
        actions: &[Action],
        limit: i32,
        event: &mut Listener<'_>,
        debug: Option<&dyn Fn(Pos)>,
        physics: Option<&Physics<'_>>,
        writable: &mut dyn FnMut(Pos) -> bool,
    ) -> Batch {
        let mut chain = Chain {
            signals: self,
            debug,
            physics,
            event,
            writable,
            limit,
            batch: Batch::default(),
        };
        for &action in actions {
            match action {
                Action::Use(pos) => chain.control(pos, false),
                Action::Plate(pos, signal) => chain.plate(pos, signal),
                Action::Detector(pos, pressed) => chain.detector(pos, pressed),
                Action::Tripwire(pos, pressed) => chain.trip_contact(pos, pressed),
                Action::PlaceHook(pos) => chain.hook_placed(pos, false),
                Action::SongChanged(pos) => chain.group(pos),
                Action::TrappedChest(pos) | Action::SensorNotify(pos) => {
                    // TrappedChestBlockEntity.signalOpenCount also notifies
                    // the neighbors of the strongly powered block below.
                    chain.group(pos);
                    chain.group(offset(pos, 0));
                }
                Action::TargetHit(pos, strength) => chain.target(pos, Some(strength), 8),
                Action::ArrowHit(pos, strength) => chain.target(pos, Some(strength), 20),
                Action::LightningStrike(pos) => chain.rod(pos, true),
                Action::UseGate(pos, facing) => chain.gate(pos, Some(facing)),
                Action::Resume(pos) => {
                    if let Some(id) = chain.read(pos) {
                        let state = chain.signals.registry.block_state(id).unwrap();
                        match kind(&state.name) {
                            Kind::Lever | Kind::Button(_) => chain.switch_neighbors(pos, state),
                            Kind::Comparator => {
                                chain.shape_neighbors(pos);
                                chain.front(pos, state);
                            }
                            Kind::Gate => chain.shape_neighbors(pos),
                            Kind::Door => {
                                chain.shape_neighbors(pos);
                                chain.shape_neighbors(door::other(pos, state));
                            }
                            Kind::Trapdoor => {
                                chain.shape_neighbors(pos);
                                chain.trapdoor_neighbors(pos);
                            }
                            _ => {}
                        }
                    }
                }
                Action::Tick(pos) => chain.control(pos, true),
                Action::PistonNotify(pos, id) => chain.notify_from(pos, u8::MAX, Some(id)),
                Action::Changed(pos, old) => chain.changed(pos, old),
                Action::Shape(pos) => chain.shape_neighbors(pos),
                Action::ObserverFront(pos, id) => {
                    let state = self.registry.block_state(id).unwrap();
                    // onPlace clears an unscheduled powered observer with
                    // UPDATE_KNOWN_SHAPE. Removal only notifies the output.
                    if chain.read(pos) == Some(id) {
                        chain
                            .batch
                            .set(pos, change(self.registry, state, "powered", "false"));
                    }
                    chain.front(pos, state);
                }
                Action::ObserverInput(pos, expected) => {
                    if chain.read(pos) == Some(expected) {
                        chain.shape_input(pos, None);
                    }
                }
                Action::TrapdoorWater(pos) => {
                    if let Some(id) = chain.read(pos)
                        && let Some(state) = self.registry.block_state(id)
                        && (matches!(
                            kind(&state.name),
                            Kind::Trapdoor
                                | Kind::LightningRod
                                | Kind::Rail
                                | Kind::Sensor
                                | Kind::WoodenShelf
                        ) || fence::supports(&state.name)
                            || wall::supports(&state.name))
                    {
                        chain.batch.trapdoor_water(pos, state);
                    }
                }
                Action::Recheck(pos) => chain.recheck(pos),
                Action::Neighbor(pos, source) => {
                    if let Some(id) = chain.read(pos)
                        && chain.allow_neighbor(pos, source, id)
                    {
                        chain.recheck(pos);
                    }
                }
                Action::Analog(pos) => chain.analog_neighbors(pos),
            }
        }
        chain.batch
    }
}

impl Chain<'_> {
    fn allow_neighbor(&self, pos: Pos, source: Pos, id: u32) -> bool {
        self.physics.is_none_or(|event| event(&self.batch, pos, source, id))
    }

    fn read(&self, p: Pos) -> Option<u32> {
        self.batch
            .states
            .get(&p)
            .copied()
            .or_else(|| (self.signals.read)(p))
    }

    fn view<T>(&self, f: impl FnOnce(&Signals<'_>) -> T) -> T {
        f(&Signals {
            read: &|p| self.read(p),
            analog: &AnalogInputs {
                block: &|p| {
                    self.batch
                        .outputs
                        .get(&p)
                        .copied()
                        .or_else(|| self.signals.analog.block(p))
                },
                frame: &|p, face| self.signals.analog.frame(p, face),
                openers: &|p| self.signals.analog.openers(p),
                playing: &|p| self.signals.analog.playing(p),
            },
            ..*self.signals
        })
    }

    fn binary(&mut self, pos: Pos, on: bool) -> bool {
        let next = if on { 15 } else { 0 };
        (self.writable)(pos) && (self.event)(&self.batch, pos, 15 - next, next) == i32::from(next)
    }

    fn set(&mut self, pos: Pos, id: u32) {
        self.batch.set(pos, id);
        self.shape_neighbors(pos);
    }

    // Only direct shape updates reach ObserverBlock.updateShape. Extra
    // neighborChanged calls, inventory updates and reloads do not pulse it.
    fn shape_neighbors(&mut self, pos: Pos) {
        if self.limit == 0 {
            return;
        }
        // A row of stale fence arms can change one after another. Drain
        // each changed block before the parent's next face without using
        // the call stack for every link. Block.UPDATE_LIMIT is 512.
        let mut pending = Vec::new();
        let mut next = Some((pos, 0));
        while let Some((center, start)) = next.take().or_else(|| pending.pop()) {
            for (i, &d) in SHAPE_ORDER.iter().enumerate().skip(start) {
                let at = offset(center, d);
                if self.shape_input(at, Some(d ^ 1)) && pending.len() + 1 < 512 {
                    pending.push((center, i + 1));
                    next = Some((at, 0));
                    break;
                }
            }
        }
    }

    fn neighbor_shape(&self, pos: Pos, state: &BlockState) -> Option<u32> {
        let registry = self.signals.registry;
        let read = |side| self.read(offset(pos, side));
        let next = if wall::supports(&state.name) {
            wall::shape(
                registry,
                &state.name,
                trapdoor::wet(state),
                Some(state),
                read,
            )?
        } else {
            mushroom_shape(&state.name, |side| {
                read(side)
                    .and_then(|id| registry.block_state(id))
                    .map_or_else(
                        || prop(state, NAMES[side]) == "false",
                        |other| other.name == state.name,
                    )
            })
        };
        crate::chunk_wire::ChunkIds::block_id(registry, &next)
    }

    // A changed fence or pane requests another group of six notifications.
    fn shape_input(&mut self, pos: Pos, from: Option<usize>) -> bool {
        let Some(id) = self.read(pos) else {
            return false;
        };
        let state = self.signals.registry.block_state(id).unwrap();
        match kind(&state.name) {
            Kind::Observer if !powered(state) && from.is_none_or(|d| direction(state) == d) => {
                // Unlike diodes, observers do not check willTickThisTick.
                self.batch.schedule(pos, 2);
            }
            Kind::Note if matches!(from, Some(0 | 1)) => {
                if let Some(next) = self.view(|v| v.note_shape(pos, state))
                    && next != id
                    && (self.writable)(pos)
                {
                    self.batch.set(pos, next);
                    return true;
                }
            }
            Kind::Head if from == Some(direction(state) ^ 1) => {
                self.check_head(pos, state, false);
            }
            Kind::Hook if from == Some(direction(state) ^ 1) => {
                return self.hook_support(pos, state);
            }
            Kind::Tripwire => {
                if let Some(dir @ 2..=5) = from {
                    let next = self.view(|v| tripwire::arm(v, pos, id, dir));
                    if next != id && (self.writable)(pos) {
                        self.batch.set(pos, next);
                        return true;
                    }
                }
            }
            Kind::Bell => {
                if let Some(from) = from
                    && let Some(next) = self.view(|v| bell::shape(v, pos, state, from))
                    && next != id
                    && (self.writable)(pos)
                {
                    self.batch.set(pos, next);
                    return true;
                }
            }
            Kind::Gate => {
                if let Some(dir) = from {
                    self.gate_shape(pos, id, dir);
                }
            }
            Kind::Door => {
                if let Some(dir @ 0..=1) = from {
                    self.door_shape(pos, state, id, dir);
                }
            }
            Kind::Trapdoor | Kind::LightningRod | Kind::Rail | Kind::Sensor | Kind::WoodenShelf
                if from.is_some() =>
            {
                self.batch.trapdoor_water(pos, state)
            }
            Kind::Other if state.name == sulfur::ID => {
                if let Some(next) = self.view(|v| v.sulfur_shape(pos, state))
                    && next != id
                    && (self.writable)(pos)
                {
                    self.batch.set(pos, next);
                    return true;
                }
            }
            Kind::Other
                if from.is_some() && (wall::supports(&state.name) || mushroom(&state.name)) =>
            {
                self.batch.trapdoor_water(pos, state);
                if let Some(next) = self.neighbor_shape(pos, state)
                    && next != id
                    && (self.writable)(pos)
                {
                    self.batch.set(pos, next);
                    return true;
                }
            }
            Kind::Other if from.is_some() && fence::supports(&state.name) => {
                // Both FenceBlock and IronBarsBlock request a fluid tick
                // before testing the axis or comparing the old arm.
                self.batch.trapdoor_water(pos, state);
                if let Some(dir @ 2..=5) = from
                    && let Some(neighbor) = self.read(offset(pos, dir))
                    && let Some(next) = fence::update(self.signals.registry, id, dir, neighbor)
                    && next != id
                    && (self.writable)(pos)
                {
                    self.batch.set(pos, next);
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    // BasePressurePlateBlock.checkPressed uses UPDATE_CLIENTS and then
    // explicitly notifies around both the plate and its supporting block.
    fn plate(&mut self, pos: Pos, strength: u8) {
        let Some(id) = self.read(pos) else {
            return;
        };
        let registry = self.signals.registry;
        let state = registry.block_state(id).unwrap();
        let Kind::Plate(plate) = kind(&state.name) else {
            return;
        };
        if !(self.writable)(pos) {
            return;
        }
        let old = plate.current(state);
        let signal = if old == strength {
            i32::from(old)
        } else {
            (self.event)(&self.batch, pos, old, strength)
        };
        if signal != i32::from(old) {
            let Some(next) = plate.updated(registry, state, signal) else {
                // Invalid analog override. Keep a pressed plate live.
                if old > 0 {
                    self.batch.schedule(pos, plate.delay());
                }
                return;
            };
            if next != id {
                self.set(pos, next);
            }
            self.group(pos);
            self.group(offset(pos, 0));
            if (old > 0) != (signal > 0) {
                self.batch.effects.push(Effect::Sound(
                    pos,
                    cue(registry, registry.block_state(next).unwrap()),
                ));
            }
        }
        if signal > 0 {
            self.batch.schedule(pos, plate.delay());
        }
    }

    fn target(&mut self, pos: Pos, hit: Option<u8>, duration: u8) {
        let Some(id) = self.read(pos) else { return };
        let registry = self.signals.registry;
        let state = registry.block_state(id).unwrap();
        if kind(&state.name) != Kind::Target || !(self.writable)(pos) {
            return;
        }
        let old = number(state);
        let strength = hit.unwrap_or(0);
        if old != strength {
            let result = (self.event)(&self.batch, pos, old, strength);
            // A positive release veto keeps the old power without a retry.
            // On impact a listener can instead choose any valid level.
            let power = if hit.is_none() {
                if result > 0 {
                    return;
                }
                0
            } else {
                let Some(level) = usize::try_from(result).ok().filter(|&n| n < LEVELS.len()) else {
                    return;
                };
                level
            };
            if power != usize::from(old) {
                self.batch
                    .set(pos, change(registry, state, "power", LEVELS[power]));
                self.changed(pos, Some(id));
            }
        }
        // Even a zero-strength impact holds the first deadline against later hits.
        if hit.is_some() {
            self.batch.schedule(pos, duration);
        }
    }

    fn rod(&mut self, pos: Pos, on: bool) {
        let Some(id) = self.read(pos) else { return };
        let registry = self.signals.registry;
        let state = registry.block_state(id).unwrap();
        if kind(&state.name) != Kind::LightningRod {
            return;
        }
        if powered(state) != on {
            if !self.binary(pos, on) {
                self.batch.veto = true;
                return;
            }
            self.batch
                .set(pos, change(registry, state, "powered", boolean(on)));
            self.changed(pos, Some(id));
        }
        // Every strike updates the block at the rod's base. A second
        // strike during a pulse leaves the first release tick in place.
        self.group(offset(pos, direction(state) ^ 1));
        if on {
            self.batch.schedule(pos, 8);
        }
    }

    fn control(&mut self, pos: Pos, tick: bool) {
        let Some(id) = self.read(pos) else { return };
        let registry = self.signals.registry;
        let state = registry.block_state(id).unwrap();
        let kind = kind(&state.name);
        if tick && kind == Kind::Hook {
            self.hook_placed(pos, true);
            return;
        }
        if kind == Kind::Lectern {
            let on = !tick;
            // LecternBlock.changePowered fires a binary event only for an
            // actual transition. Even an unchanged state calls updateBelow.
            let changing = powered(state) != on;
            if !changing || self.binary(pos, on) {
                if changing {
                    self.batch
                        .set(pos, change(registry, state, "powered", boolean(on)));
                    self.changed(pos, Some(id));
                }
                self.group(offset(pos, 0));
            }
            // signalPageChange schedules even if the rising edge was vetoed.
            // Loaded::schedule keeps the first deadline on rapid page turns.
            if on {
                self.batch.schedule(pos, 2);
            }
            return;
        }
        if !tick && kind == Kind::Door {
            self.door(pos, state, true);
            return;
        }
        if !tick && kind == Kind::Trapdoor && trapdoor::by_hand(state) {
            let open = !trapdoor::open(state);
            self.set(pos, change(registry, state, "open", boolean(open)));
            self.batch.resume = true;
            self.trapdoor_neighbors(pos);
            self.batch.trapdoor_water(pos, state);
            self.batch.effects.push(Effect::TrapdoorSound(
                pos,
                trapdoor::sound(registry, state, open),
                true,
            ));
            self.batch.opening(pos, open, true);
            return;
        }
        if tick && kind == Kind::LightningRod {
            self.rod(pos, false);
            return;
        }
        if tick && kind == Kind::Target {
            self.target(pos, None, 0);
            return;
        }
        if tick && kind == Kind::Observer {
            let on = !powered(state);
            if self.binary(pos, on) {
                // UPDATE_CLIENTS still emits shape updates. A downstream
                // observer is scheduled before our own falling edge.
                self.set(pos, change(registry, state, "powered", boolean(on)));
                if on {
                    self.batch.schedule(pos, 2);
                }
                self.front(pos, state);
            }
            return;
        }
        if kind == Kind::Comparator {
            let state = if tick {
                state
            } else {
                let next = comparator::cycle(registry, state);
                let changed = registry.block_state(next).unwrap();
                self.batch
                    .effects
                    .push(Effect::Sound(pos, cue(registry, changed)));
                self.set(pos, next);
                changed
            };
            self.refresh_comparator(pos, state);
            return;
        }
        if tick && kind == Kind::Repeater {
            if let Some((on, delay)) = self.view(|v| repeater::tick(v, pos, state))
                && self.binary(pos, on)
            {
                self.set(pos, change(registry, state, "powered", boolean(on)));
                self.front(pos, state);
                self.batch.prioritized(pos, delay, repeater::VERY_HIGH);
            }
            return;
        }
        if tick && kind == Kind::Lamp {
            let Some(has_signal) = self.view(|v| v.powered_at(pos)) else {
                return;
            };
            let (next, _) = receiver(registry, id, has_signal, true);
            if next != id && self.binary(pos, false) {
                self.set(pos, next);
            }
            return;
        }
        let (next, delay) = if tick {
            receiver(registry, id, false, true)
        } else {
            press(registry, id)
        };
        if next == id {
            return;
        }
        if !self.binary(pos, !powered(state)) {
            self.batch.veto = true;
            return;
        }
        self.batch.set(pos, next);
        self.batch.resume = true;
        self.switch_neighbors(pos, state);
        self.batch.schedule(pos, delay);
        self.batch.effects.push(Effect::Sound(
            pos,
            cue(registry, registry.block_state(next).unwrap()),
        ));
        let event = if powered(state) {
            "minecraft:block_deactivate"
        } else {
            "minecraft:block_activate"
        };
        self.batch.events.push((pos, event, !tick));
    }

    fn refresh_comparator(&mut self, pos: Pos, state: &BlockState) {
        let Some((old, new)) =
            self.view(|v| Some((v.analog.block(pos)?, comparator::calculate(v, pos, state)?)))
        else {
            return;
        };
        // ComparatorBlock updates the entity before the binary event.
        // A veto suppresses the power change and both front notifications.
        if old != new {
            self.batch.outputs.insert(pos, new);
            self.batch.effects.push(Effect::Output(pos, new));
        } else if comparator::subtract(state) {
            return;
        }
        let on = new > 0;
        if on != powered(state) {
            if !self.binary(pos, on) {
                return;
            }
            self.set(
                pos,
                change(self.signals.registry, state, "powered", boolean(on)),
            );
        }
        self.batch.resume = true;
        self.front(pos, state);
    }

    fn switch_neighbors(&mut self, pos: Pos, state: &BlockState) {
        // UPDATE_ALL updates neighbors before shapes. Then the switch
        // explicitly notifies neighbors at itself and its support.
        self.group(pos);
        self.shape_neighbors(pos);
        self.group(pos);
        self.group(offset(pos, direction(state) ^ 1));
    }

    fn front(&mut self, at: Pos, state: &BlockState) {
        let d = direction(state);
        let front = offset(at, d ^ 1);
        // DiodeBlock first calls neighborChanged on the output block,
        // then updates the other five neighbors around that block.
        self.notify(at, 1 << (d ^ 1));
        self.notify(front, !(1 << d));
        self.update_lock(front, d);
    }

    fn group(&mut self, at: Pos) {
        self.notify(at, u8::MAX);
    }

    fn notify(&mut self, at: Pos, faces: u8) {
        self.notify_from(at, faces, None);
    }
    fn notify_from(&mut self, at: Pos, faces: u8, source: Option<u32>) {
        if self.limit == 0 {
            return;
        }
        #[cfg(test)]
        self.batch.notifications.push((at, faces));
        let mut count = 1;
        let mut stack = vec![(at, 0usize, faces)];
        while let Some((center, i, mask)) = stack.pop() {
            if i + 1 < ORDER.len() {
                stack.push((center, i + 1, mask));
            }
            if mask & (1 << ORDER[i]) == 0 {
                continue;
            }
            let p = offset(center, ORDER[i]);
            let Some(id) = self.read(p) else { continue };
            if let Some(debug) = self.debug {
                debug(p);
            }
            if !self.allow_neighbor(p, center, id) {
                continue;
            }
            let state = self.signals.registry.block_state(id).unwrap();
            let limit = self.limit;
            let mut enqueue = |origins: &[Pos]| {
                let accepted = if limit < 0 {
                    origins.len()
                } else {
                    origins.len().min((limit - count) as usize)
                };
                count += accepted as i32;
                stack.extend(origins[..accepted].iter().rev().map(|&q| (q, 0, u8::MAX)));
            };
            match kind(&state.name) {
                Kind::Other if state.name == "minecraft:tnt" => self.tnt(p),
                Kind::Torch => self.torch(p, state),
                Kind::Piston => self.check_piston(p, id),
                Kind::Head => self.check_head(p, state, true),
                Kind::Dispenser => self.dispenser(p, state),
                Kind::Crafter => self.crafter(p, state),
                Kind::WoodenShelf => self.shelf_power(p, state),
                Kind::Repeater | Kind::Comparator => self.diode(p, state),
                Kind::Gate => self.gate(p, None),
                Kind::Bell => self.bell(p, state),
                Kind::Note | Kind::Skull if self.music(p, state) => enqueue(&[p]),
                Kind::Rail => {
                    let changed = if center == at { source } else { None };
                    let signal = changed
                        .or_else(|| self.read(center))
                        .and_then(|id| self.signals.registry.block_metadata(id))
                        .is_some_and(|m| m.signal_source);
                    enqueue(&self.rail_neighbor(p, state, signal));
                }
                Kind::Door => {
                    // DoorBlock ignores neighborChanged from its own block.
                    if !self
                        .read(center)
                        .and_then(|id| self.signals.registry.block_state(id))
                        .is_some_and(|source| source.name == state.name)
                    {
                        self.door(p, state, false);
                    }
                }
                Kind::Trapdoor => {
                    if let Some(above) = self.power_trapdoor(p, state) {
                        enqueue(&wire_neighbors(above));
                    }
                }
                Kind::Wire if self.wire(p, id) => enqueue(&wire_neighbors(p)),
                Kind::Lamp | Kind::Bulb | Kind::Hopper if self.receive(p, id) => {
                    enqueue(&[p]);
                    self.analog_neighbors(p);
                }
                _ => {}
            }
        }
    }

    fn wire(&mut self, p: Pos, id: u32) -> bool {
        let registry = self.signals.registry;
        let state = registry.block_state(id).unwrap();
        let Some(target) = self.view(|v| v.checked(|v| v.target(p))) else {
            return false;
        };
        let old = number(state);
        if old == target || !(self.writable)(p) {
            return false;
        }
        let result = (self.event)(&self.batch, p, old, target);
        if !(0..=15).contains(&result) || result == i32::from(old) {
            return false;
        }
        self.set(p, change(registry, state, "power", LEVELS[result as usize]));
        true
    }

    fn music(&mut self, pos: Pos, state: &BlockState) -> bool {
        let Some(on) = self.view(|v| v.powered_at(pos)) else {
            return false;
        };
        if on == powered(state) || !self.binary(pos, on) {
            return false;
        }
        let note = state.name == music::NOTE;
        if note && on {
            self.batch.events.push((pos, music::PLAY, false));
        }
        self.set(
            pos,
            change(self.signals.registry, state, "powered", boolean(on)),
        );
        // Heads update clients and shapes only. A note block also sends
        // ordinary neighbor notifications on both edges of a pulse.
        note
    }

    fn bell(&mut self, pos: Pos, state: &BlockState) {
        let Some(on) = self.view(|v| v.powered_at(pos)) else {
            return;
        };
        if on == powered(state) || !self.binary(pos, on) {
            return;
        }
        let props = state
            .pairs()
            .map(|(k, v)| (k, if k == "powered" { boolean(on) } else { v }))
            .collect::<Vec<_>>();
        let Some(next) = self.signals.registry.block_state_id(&state.name, &props) else {
            return;
        };
        if on {
            self.batch.effects.push(Effect::Bell(pos, direction(state)));
        }
        self.set(pos, next);
    }

    fn gate_shape(&mut self, pos: Pos, id: u32, from: usize) {
        if let Some(next) = self.view(|v| gate::shape(v, pos, from))
            && next != id
            && (self.writable)(pos)
        {
            self.set(pos, next);
        }
    }

    fn gate(&mut self, pos: Pos, player: Option<usize>) {
        let registry = self.signals.registry;
        let Some(state) = self.read(pos).and_then(|id| registry.block_state(id)) else {
            return;
        };
        if kind(&state.name) != Kind::Gate {
            return;
        }
        let (next, opening) = if let Some(facing) = player {
            if !(2..6).contains(&facing) || !(self.writable)(pos) {
                return;
            }
            let Some(id) = gate::toggle(registry, state, facing) else {
                return;
            };
            (id, !gate::open(state))
        } else {
            let Some(on) = self.view(|v| v.powered_at(pos)) else {
                return;
            };
            let Some(id) = gate::power(registry, state, on) else {
                return;
            };
            if !self.binary(pos, on) {
                return;
            }
            (id, on)
        };
        self.set(pos, next);
        self.batch.resume |= player.is_some();
        // FenceGateBlock emits sound after setting the state, and a
        // POWERED-only transition is silent.
        if opening != gate::open(state) {
            self.batch.effects.push(Effect::TrapdoorSound(
                pos,
                gate::sound(registry, state, opening),
                player.is_some(),
            ));
            self.batch.opening(pos, opening, player.is_some());
        }
    }

    // A single click or power edge changes the primary half; Java then
    // copies its state to the other half in updateShape. Check both before
    // exposing a vote, a sound, or a change to either observer.
    fn door(&mut self, pos: Pos, state: &BlockState, manual: bool) {
        let registry = self.signals.registry;
        let Some([_, (mate, _)]) = self.view(|v| door::pair(v, pos)) else {
            return;
        };
        let (ids, opening) = if manual {
            (door::toggle(registry, state), !door::open(state))
        } else {
            let Some(on) = self.view(|v| v.door_powered(pos, mate)) else {
                return;
            };
            (door::power(registry, state, on), on)
        };
        let Some([first, second]) = ids else { return };
        if !(self.writable)(mate)
            || !(if manual {
                (self.writable)(pos)
            } else {
                self.binary(pos, opening)
            })
        {
            return;
        }
        if !manual && opening != door::open(state) {
            self.batch.effects.push(Effect::TrapdoorSound(
                pos,
                door::sound(registry, state, opening),
                false,
            ));
            self.batch.opening(pos, opening, false);
        }
        self.batch.set(pos, first);
        self.batch.set(mate, second);
        self.shape_neighbors(pos);
        self.shape_neighbors(mate);
        if manual {
            self.batch.resume = true;
            self.batch.effects.push(Effect::TrapdoorSound(
                pos,
                door::sound(registry, state, opening),
                true,
            ));
            self.batch.opening(pos, opening, true);
        }
    }

    fn door_shape(&mut self, pos: Pos, state: &BlockState, id: u32, from: usize) {
        let mate = door::other(pos, state);
        if !(-64..320).contains(&mate[1]) {
            return;
        }
        let Some(next) = self.view(|v| door::shape(v, pos, from)) else {
            return;
        };
        if next == id {
            return;
        }
        let Some(other) = self
            .read(mate)
            .and_then(|id| self.signals.registry.block_state(id))
        else {
            return;
        };
        if !(self.writable)(pos) || !(self.writable)(mate) {
            return;
        }
        // Losing the floor removes the whole door. Only the lower half
        // carries loot. Never remove an unrelated block occupying the top.
        if from == 0 && !door::upper(state) && kind(&other.name) == Kind::Door && door::upper(other)
        {
            self.batch.set(pos, next);
            self.batch.set(mate, next);
            self.shape_neighbors(pos);
            self.shape_neighbors(mate);
        } else {
            self.set(pos, next);
        }
    }

    fn trapdoor_neighbors(&mut self, pos: Pos) {
        // UPDATE_CLIENTS still updates shapes and can remove attachments
        // that just lost their support.
        if self.limit != 0 {
            for d in SHAPE_ORDER {
                self.update_shape(offset(pos, d), d >= 2);
            }
        }
    }

    fn power_trapdoor(&mut self, pos: Pos, state: &BlockState) -> Option<Pos> {
        let signal = self.view(|v| v.powered_at(pos))?;
        if signal == powered(state) || !self.binary(pos, signal) {
            return None;
        }
        let registry = self.signals.registry;
        let mut removed = None;
        if signal != trapdoor::open(state) {
            // Paper removes dust before a redstone-driven opening. The
            // collecting updater drains the resulting groups after this
            // transition. A veto above leaves both blocks intact.
            let above = offset(pos, 1);
            if signal && self.view(|v| v.wire(above).is_some()) {
                self.set(
                    above,
                    registry.default_block_state("minecraft:air").unwrap(),
                );
                removed = Some(above);
            }
            self.batch.effects.push(Effect::TrapdoorSound(
                pos,
                trapdoor::sound(registry, state, signal),
                false,
            ));
            self.batch.opening(pos, signal, false);
        }
        self.set(pos, trapdoor::signal(registry, state, signal));
        self.trapdoor_neighbors(pos);
        self.batch.trapdoor_water(pos, state);
        removed
    }

    // CrafterBlock looks only at the machine itself. Its four-tick
    // scheduled craft survives loss of power, but the animation clears.
    fn crafter(&mut self, pos: Pos, state: &BlockState) {
        let Some(on) = self.view(|v| v.powered_at(pos)) else {
            return;
        };
        if prop(state, "triggered") == boolean(on) || !(self.writable)(pos) {
            return;
        }
        let registry = self.signals.registry;
        let mut next = change(registry, state, "triggered", boolean(on));
        if on {
            self.batch.schedule(pos, 4);
        } else {
            next = change(
                registry,
                registry.block_state(next).unwrap(),
                "crafting",
                "false",
            );
        }
        self.set(pos, next);
    }

    // DispenserBlock.neighborChanged also checks the block above. Only
    // a neighbor notification, not the placement itself, starts the pulse.
    fn dispenser(&mut self, pos: Pos, state: &BlockState) {
        let Some(on) =
            self.view(|v| v.checked(|v| v.best(pos, true) > 0 || v.best(offset(pos, 1), true) > 0))
        else {
            return;
        };
        if prop(state, "triggered") == boolean(on) || !(self.writable)(pos) {
            return;
        }
        if on {
            self.batch.schedule(pos, 4);
        }
        // UPDATE_CLIENTS includes observer shape notifications. Removing
        // power clears TRIGGERED without cancelling the outstanding tick.
        self.set(
            pos,
            change(self.signals.registry, state, "triggered", boolean(on)),
        );
    }

    // Only bulbs request a fresh neighbor group. A lamp's UPDATE_CLIENTS
    // does not, and a falling lamp requests a tick before firing any event.
    fn receive(&mut self, p: Pos, id: u32) -> bool {
        let Some(on) = self.view(|v| v.powered_at(p)) else {
            return false;
        };
        let registry = self.signals.registry;
        let (next, delay) = receiver(registry, id, on, false);
        self.batch.schedule(p, delay);
        if next == id {
            return false;
        }
        let state = registry.block_state(next).unwrap();
        // HopperBlock.checkPoweredState uses UPDATE_CLIENTS. Shape
        // updates still reach observers, without a BlockRedstoneEvent
        // or a second notification to the neighboring circuit.
        if kind(&state.name) == Kind::Hopper {
            // Deferring only the write would expose its shape change to
            // an observer in another chunk before the hopper unlocked.
            if (self.writable)(p) {
                self.set(p, next);
            }
            return false;
        }
        if !self.binary(p, on) {
            return false;
        }
        let bulb = kind(&state.name) == Kind::Bulb;
        if bulb && on {
            self.batch
                .effects
                .push(Effect::Sound(p, cue(registry, state)));
        }
        self.set(p, next);
        bulb
    }

    fn torch(&mut self, pos: Pos, state: &BlockState) {
        if let Some(powered) = self.view(|v| torch::input(v, pos, state)) {
            // The owning chunk checks willTickThisTick again at insertion.
            self.batch
                .schedule(pos, torch::delay(state, powered, false));
        }
    }

    fn analog_neighbors(&mut self, pos: Pos) {
        // Level.updateNeighbourForOutputSignal also probes through one
        // conducting block. Only the comparator receives this notification.
        for d in [2, 5, 3, 4] {
            let mut at = offset(pos, d);
            if self.view(|v| v.conductor(at)) {
                at = offset(at, d);
            }
            if let Some(id) = self.read(at)
                && let Some(state) = self.signals.registry.block_state(id)
                && kind(&state.name) == Kind::Comparator
                && self.allow_neighbor(at, pos, id)
            {
                self.diode(at, state);
            }
        }
    }

    fn diode(&mut self, p: Pos, state: &BlockState) {
        let neighbor = if kind(&state.name) == Kind::Comparator {
            comparator::neighbor
        } else {
            repeater::neighbor
        };
        if let Some((delay, priority)) = self.view(|v| neighbor(v, p, state)) {
            self.batch.prioritized(p, delay, priority);
        }
    }

    fn update_lock(&mut self, p: Pos, from: usize) {
        let Some(id) = self.read(p) else { return };
        let state = self.signals.registry.block_state(id).unwrap();
        if kind(&state.name) == Kind::Repeater
            && let Some(next) = self.view(|v| repeater::updated_shape(v, p, state, from))
            && next != id
        {
            self.set(p, next);
        }
    }

    fn check_piston(&mut self, pos: Pos, id: u32) {
        let state = self.signals.registry.block_state(id).unwrap();
        if self.view(|v| piston::signal(v, pos, direction(state))) == Some(!piston::extended(state))
            && (self.writable)(pos)
        {
            self.batch.effects.push(Effect::Piston(pos, id));
        }
    }

    fn check_head(&mut self, pos: Pos, head: &BlockState, forward: bool) {
        let dir = direction(head);
        let at = offset(pos, dir ^ 1);
        let Some(id) = self.read(at) else { return };
        let registry = self.signals.registry;
        let state = registry.block_state(id).unwrap();
        if state.name == piston::MOVING && direction(state) == dir {
            return;
        }
        if piston::base(&state.name)
            && piston::extended(state)
            && direction(state) == dir
            && piston::matches_head(head, state.name == piston::STICKY, dir)
        {
            if forward {
                self.check_piston(at, id);
            }
        } else if (self.writable)(pos) {
            let old = self.read(pos);
            self.batch
                .set(pos, registry.default_block_state("minecraft:air").unwrap());
            self.changed(pos, old);
        }
    }

    fn tnt(&mut self, pos: Pos) {
        if self.view(|v| v.powered_at(pos)) == Some(true)
            && (self.writable)(pos)
            && !self.batch.tnt.contains(&pos)
        {
            self.batch.tnt.push(pos);
        }
    }

    fn recheck(&mut self, p: Pos) {
        let Some(id) = self.read(p) else { return };
        let registry = self.signals.registry;
        let state = registry.block_state(id).unwrap();
        match kind(&state.name) {
            Kind::Other if state.name == "minecraft:tnt" => self.tnt(p),
            Kind::Other if state.name == sulfur::ID => {
                if self.shape_input(p, None) {
                    self.shape_neighbors(p);
                }
            }
            Kind::Wire
            | Kind::Button(_)
            | Kind::Plate(_)
            | Kind::Lever
            | Kind::Torch
            | Kind::Repeater
            | Kind::Comparator
                if self.view(|v| v.supported(p, state)) == Some(false) =>
            {
                self.batch
                    .set(p, registry.default_block_state("minecraft:air").unwrap());
                self.changed(p, Some(id));
            }
            Kind::Torch => self.torch(p, state),
            Kind::Repeater => {
                self.update_lock(p, 1);
                self.diode(p, state);
            }
            Kind::Comparator => self.diode(p, state),
            Kind::Piston => self.check_piston(p, id),
            Kind::Head => self.check_head(p, state, true),
            Kind::Rail => self.rail_placed(p, state, false),
            Kind::Hook => {
                if self.hook_support(p, state) {
                    self.shape_neighbors(p);
                } else {
                    self.hook_placed(p, true);
                }
            }
            Kind::Tripwire => {
                let next = self.view(|v| tripwire::refresh(v, p, id));
                if next != id && (self.writable)(p) {
                    self.set(p, next);
                }
            }
            Kind::Bell => self.bell(p, state),
            Kind::Note | Kind::Skull => {
                let mut current = state;
                if state.name == music::NOTE
                    && let Some(next) = self.view(|v| v.note_shape(p, state))
                    && next != id
                    && (self.writable)(p)
                {
                    self.set(p, next);
                    current = registry.block_state(next).unwrap();
                }
                if self.music(p, current) {
                    self.group(p);
                }
            }
            Kind::Gate => {
                self.gate_shape(p, id, gate::side(direction(state)));
                self.gate(p, None);
            }
            Kind::Door => {
                let lower = if door::upper(state) { offset(p, 0) } else { p };
                if let Some(lower_id) = self.read(lower)
                    && let Some(bottom) = registry.block_state(lower_id)
                    && kind(&bottom.name) == Kind::Door
                    && !door::upper(bottom)
                    && self.view(|v| v.supported(lower, bottom)) == Some(false)
                {
                    self.door_shape(lower, bottom, lower_id, 0);
                } else {
                    self.door(p, state, false);
                }
            }
            Kind::Trapdoor => {
                if let Some(above) = self.power_trapdoor(p, state) {
                    for center in wire_neighbors(above) {
                        self.group(center);
                    }
                }
            }
            Kind::Other if wall::supports(&state.name) || mushroom(&state.name) => {
                if let Some(next) = self.neighbor_shape(p, state)
                    && next != id
                    && (self.writable)(p)
                {
                    self.batch.trapdoor_water(p, state);
                    self.set(p, next);
                }
            }
            Kind::Other if fence::supports(&state.name) => {
                // Reconcile a newly available seam or a deferred edit in
                // one write. An unloaded side retains its recorded arm.
                let mut next = id;
                for d in 2..6 {
                    if let Some(neighbor) = self.read(offset(p, d))
                        && let Some(updated) = fence::update(registry, next, d, neighbor)
                    {
                        next = updated;
                    }
                }
                if next != id && (self.writable)(p) {
                    self.batch.trapdoor_water(p, state);
                    self.set(p, next);
                }
            }
            Kind::Dispenser => self.dispenser(p, state),
            Kind::Crafter => self.crafter(p, state),
            Kind::WoodenShelf => self.shelf_power(p, state),
            Kind::Other if state.name.ends_with("_stairs") => self.stair(p, state),
            Kind::Wire => {
                let next = self.shape(p, id);
                if self.wire(p, next) {
                    for center in wire_neighbors(p) {
                        self.group(center);
                    }
                }
            }
            Kind::Lamp | Kind::Bulb | Kind::Hopper if self.receive(p, id) => {
                self.group(p);
                self.analog_neighbors(p);
            }
            _ => {}
        }
    }

    fn shape(&mut self, p: Pos, id: u32) -> u32 {
        let next = self
            .view(|v| v.checked(|v| v.shape(p, id, false, false)))
            .unwrap_or(id);
        if id != next {
            self.set(p, next);
        }
        next
    }

    fn stair(&mut self, pos: Pos, state: &BlockState) {
        let registry = self.signals.registry;
        if let Some(shape) =
            placement::stair_shape(pos, state, |p| registry.block_state(self.read(p)?))
            && shape != prop(state, "shape")
        {
            self.set(pos, change(registry, state, "shape", shape));
        }
    }

    fn changed(&mut self, pos: Pos, old: Option<u32>) {
        let registry = self.signals.registry;
        let Some(id) = self.read(pos) else { return };
        let state = registry.block_state(id).unwrap();
        let previous = old.and_then(|id| registry.block_state(id));
        let removed = previous.filter(|s| s.name != state.name);
        if let Some(before) = removed {
            match kind(&before.name) {
                Kind::Tripwire => self.trip_source(pos, before, true),
                Kind::Hook => self.hook_removed(pos, before),
                Kind::Rail => {
                    let mut groups = Vec::new();
                    Self::rail_removed(pos, before, &mut groups);
                    for at in groups {
                        self.group(at);
                    }
                }
                Kind::Sensor if prop(before, "sculk_sensor_phase") == "active" => {
                    self.group(pos);
                    self.group(offset(pos, 0));
                }
                Kind::Plate(plate) if plate.current(before) > 0 => {
                    self.group(pos);
                    self.group(offset(pos, 0));
                }
                Kind::Lectern if powered(before) => self.group(offset(pos, 0)),
                Kind::TrappedChest => self.group(offset(pos, 0)),
                Kind::WoodenShelf => self.shelf_links(pos, before, false),
                Kind::LightningRod if powered(before) => {
                    self.group(offset(pos, direction(before) ^ 1));
                }
                Kind::Lever | Kind::Button(_) if powered(before) => {
                    self.group(pos);
                    self.group(offset(pos, direction(before) ^ 1));
                }
                Kind::Repeater | Kind::Comparator => self.front(pos, before),
                Kind::Wire | Kind::Torch => {
                    for d in 0..6 {
                        self.group(offset(pos, d));
                    }
                }
                _ => {}
            }
        }
        if matches!(kind(&state.name), Kind::Repeater | Kind::Comparator) {
            self.front(pos, state);
        }
        if kind(&state.name) == Kind::Torch {
            // LevelChunk calls onPlace even when only LIT changed.
            for d in 0..6 {
                self.group(offset(pos, d));
            }
        }
        let placed = previous.is_none_or(|s| s.name != state.name);
        if kind(&state.name) == Kind::WoodenShelf && (self.writable)(pos) {
            self.shelf_placed(pos, state, previous);
        }
        if placed && state.name == "minecraft:tnt" {
            self.tnt(pos);
        }
        if placed && kind(&state.name) == Kind::Piston {
            self.check_piston(pos, id);
        }
        if placed && kind(&state.name) == Kind::Tripwire {
            self.trip_source(pos, state, false);
        }
        if placed && kind(&state.name) == Kind::Rail {
            self.rail_placed(pos, state, true);
        }
        if placed && kind(&state.name) == Kind::LightningRod && powered(state) {
            // onPlace also runs when a powered rod changes oxidation stage.
            self.batch.schedule(pos, 8);
        }
        if placed
            && matches!(
                kind(&state.name),
                Kind::Wire | Kind::Bulb | Kind::Lamp | Kind::Hopper
            )
        {
            self.recheck(pos);
            if state.name == DUST {
                for d in [1, 0] {
                    self.group(offset(pos, d));
                }
            }
        }
        if state.name == DUST || removed.is_some_and(|s| s.name == DUST) {
            for step in [false, true] {
                for d in [2, 5, 3, 4] {
                    let mut p = offset(pos, d);
                    if step {
                        p = offset(p, usize::from(self.view(|v| v.conductor(p))));
                    }
                    if self.view(|v| v.wire(p).is_some()) {
                        self.group(p);
                        for face in 0..6 {
                            self.group(offset(p, face));
                        }
                    }
                }
            }
        }
        // Level.notifyAndUpdatePhysics supplies the old block as source.
        self.notify_from(pos, u8::MAX, old);
        if comparator::has_analog(state) || removed.is_some_and(comparator::has_analog) {
            self.analog_neighbors(pos);
        }
        if old != Some(id) {
            self.shape_neighbors(pos);
        }
        for d in ORDER {
            let p = offset(pos, d);
            self.update_shape(p, d >= 2);
            if d >= 2 {
                self.update_shape(offset(p, 0), false);
                self.update_shape(offset(p, 1), false);
            }
        }
        // Inserting or taking the book resets POWERED without an event.
        // LecternBlock.resetBookState also notifies around the support.
        if kind(&state.name) == Kind::Lectern
            && previous.is_some_and(|s| {
                s.name == state.name && prop(s, "has_book") != prop(state, "has_book")
            })
        {
            self.group(offset(pos, 0));
        }
    }

    fn update_shape(&mut self, p: Pos, horizontal: bool) {
        let Some(id) = self.read(p) else { return };
        let state = self.signals.registry.block_state(id).unwrap();
        if horizontal && state.name.ends_with("_stairs") {
            self.stair(p, state);
            return;
        }
        if !matches!(
            kind(&state.name),
            Kind::Button(_)
                | Kind::Plate(_)
                | Kind::Lever
                | Kind::Wire
                | Kind::Torch
                | Kind::Repeater
                | Kind::Comparator
        ) {
            return;
        }
        if self.view(|v| v.supported(p, state)) == Some(false) {
            self.recheck(p);
        } else if state.name == DUST {
            self.shape(p, id);
        }
    }
}
