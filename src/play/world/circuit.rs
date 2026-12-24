//! All neighbour reads and state changes run on the region owner. The
//! simulation cannot load chunks or write files from the ticking thread.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::player_data::Item;
use crate::redstone::{
    Analog, AnalogInputs, Kind, Pos, Signals,
    chain::{Action, Batch, Effect},
    kind,
};
use crate::redstone::{comparator, door, fence, gate, repeater, torch, trapdoor};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicI64;

mod alternate_current;
mod analog;
mod beacon;
mod command_block;
mod conduit;
mod crafter;
mod daylight;
pub(super) use crafter::edit_crafter;
mod doors;
pub(super) mod features;
mod music;
pub(super) use music::Tone;
mod pistons;
mod plates;
pub(super) mod sulfur;
mod vibration;
pub(super) use doors::DoorEdit;
pub(super) use pistons::PistonShapes;
pub(in crate::play) use pistons::PistonSweep;
pub(super) use plates::PlateScan;
pub(super) use vibration::vibration_neighbors_ready;
pub(super) use vibration::{
    Movement, bounce, frequency, new_sensor, occluded, remove_sensor, sensor,
};
#[cfg(test)]
mod tests;
mod ticks;
use super::level_ticks::TickIndex;
use crate::world_subsystems::alternate_current::UpdateOrder;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum RedstoneImplementation {
    #[default]
    Vanilla,
    Eigencraft,
    Experimental,
    AlternateCurrent(UpdateOrder),
}

pub(super) struct Simulation {
    pub(super) environment: crate::config::EnvironmentSettings,
    registry: Arc<RegistrySnapshot>,
    recipes: Option<Arc<crate::crafting::RecipeBook>>,
    maps: Option<Arc<crate::maps::MapStore>>,
    treasure: Arc<treasure::Treasure>,
    signs: Arc<signs::Seams>,
    liquid: Weak<std::sync::OnceLock<liquid::Simulation>>,
    mobs: Weak<std::sync::OnceLock<mobs::Simulation>>,
    cooking: Weak<std::sync::OnceLock<cooking::Cooking>>,
    brewing: Weak<std::sync::OnceLock<brewing::Brewers>>,
    dirty: Arc<Dirty>,
    time: Option<time::Time>,
    disabled: bool,
    pub(super) in_place_java: bool,
    dimension: crate::level::BuiltinDimension,
    redstone_implementation: RwLock<RedstoneImplementation>,
    reload: Arc<super::reload::LiveConfig>,
    barrel_rows: u8,
    disable_chest_cat_detection: bool,
    allow_blocked_chests: bool,
    limit: i32,
    next_tick_order: Arc<AtomicI64>,
    commands: Mutex<Vec<command_block::Invocation>>,
    structure_root: PathBuf,
    structures: operator::CircuitTemplates,
    debug: Arc<crate::play::game::DebugEvents>,
    entity_events: vibration::EntityEvents,
    events: Option<RedstoneEvents>,
    physics: std::sync::OnceLock<crate::play::BlockPhysicsEvents>,
    owner: Weak<TickWorld>,
}

// Only these devices check willTickThisTick before requesting another tick.
#[derive(Clone, Copy, Eq, PartialEq, Hash)]
enum Pending {
    FloorTorch,
    WallTorch,
    Repeater,
    Comparator,
}

fn pending(name: &str) -> Option<Pending> {
    match name {
        "minecraft:redstone_torch" => Some(Pending::FloorTorch),
        "minecraft:redstone_wall_torch" => Some(Pending::WallTorch),
        "minecraft:repeater" => Some(Pending::Repeater),
        "minecraft:comparator" => Some(Pending::Comparator),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct Queue {
    pub(super) observed: bool,
    commands: command_block::Devices,
    plates: u32,
    sensors: Option<Box<[vibration::Station]>>,
    conduits: Option<Box<[conduit::Clock]>>,
    sulfur: Option<Box<[Pos]>>,
    beacons: Option<Box<[beacon::Scan]>>,
    daylight: Option<Box<[Pos]>>,
    crafting: Option<Vec<Pos>>,
    pub(super) shriekers: Option<Vec<Pos>>,
    pistons: Option<Box<pistons::State>>,
    pub(super) lids: Vec<openers::LidChange>,
    pub(super) songs: Vec<(Pos, jukebox::Playback)>,
    pub(super) compost: Vec<Pos>,
    pub(super) shelves: Vec<Pos>,
    // Only SavedTicks wait for the first startTickingChunk. New requests
    // already have live deadlines even when their chunk has never ticked.
    unpacked: bool,
    now: i64,
    torches: torch::TorchHistory,
    due: HashSet<(Pos, Pending)>,
    active: Option<bool>,
    pub(super) registration: Option<i64>,
    // Parallel to the chunk's block_ticks list. SavedTick omits subTickOrder.
    orders: Vec<i64>,
    deferred: Vec<Pos>,
    containers: Vec<Pos>,
    shapes: Vec<Shape>,
    resume: Vec<Action>,
}

// Keep the normal coordinate sort between sources. A single tree capture
// has its own insertion order, even if its cells span four chunks.
#[derive(PartialEq)]
enum Shape {
    Single(Pos),
    Capture(Box<[Pos]>),
}

impl Shape {
    fn positions(&self) -> &[Pos] {
        match self {
            Self::Single(pos) => std::slice::from_ref(pos),
            Self::Capture(positions) => positions,
        }
    }
}

impl Queue {
    pub(super) fn needs_clock(&self, activation: u64) -> bool {
        !self.observed
            || (!self.unpacked && activation != 0)
            || self.registration.is_some()
            || !self.torches.is_empty()
            || !self.resume.is_empty()
            || !self.deferred.is_empty()
    }

    pub(super) fn has_updates(&self) -> bool {
        !self.containers.is_empty()
            || !self.shapes.is_empty()
            || !self.songs.is_empty()
            || !self.compost.is_empty()
            || !self.shelves.is_empty()
            || !self.lids.is_empty()
            || self.pistons.as_ref().is_some_and(|p| !p.tones.is_empty())
    }

    #[cfg(test)]
    pub(super) fn tick_order(&self, index: usize) -> i64 {
        self.orders[index]
    }

    fn advance_clock(&mut self) {
        self.now = self.now.wrapping_add(1);
        self.torches.prune(self.now);
    }
}

fn chunk([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::play) enum SwitchUse {
    Consumed,
    Pass,
    Stale,
}

impl World {
    pub(in crate::play) fn debug_events(&self) -> Option<Arc<crate::play::game::DebugEvents>> {
        self.circuit.get().map(|circuit| circuit.debug.clone())
    }

    pub(in crate::play) fn install_block_physics(
        &self,
        events: Option<crate::play::BlockPhysicsEvents>,
    ) {
        if let (Some(circuit), Some(events)) = (self.circuit.get(), events) {
            let _ = circuit.physics.set(events);
        }
    }

    pub(in crate::play) fn install_circuit(
        &self,
        disabled: bool,
        limit: i32,
        events: Option<RedstoneEvents>,
    ) {
        let in_place_java = self.in_place_java();
        if !self.save.is_copy() || in_place_java {
            self.sign_seams.install(self);
            let simulation = Simulation {
                environment: self.environment,
                registry: self.registry.clone().unwrap(),
                recipes: self.recipes.clone(),
                maps: self.maps.clone(),
                treasure: self.treasure.clone(),
                signs: self.sign_seams.clone(),
                liquid: Arc::downgrade(&self.liquid),
                mobs: Arc::downgrade(&self.mobs),
                cooking: Arc::downgrade(&self.cooking),
                brewing: Arc::downgrade(&self.brewing),
                dirty: self.dirty.clone(),
                time: self.time.clone(),
                disabled,
                in_place_java,
                dimension: self.dimension(),
                redstone_implementation: RwLock::default(),
                reload: self.reload.clone(),
                barrel_rows: self.barrel_rows,
                disable_chest_cat_detection: self.disable_chest_cat_detection,
                allow_blocked_chests: self.chests_can_open_with_full_block_above,
                limit,
                next_tick_order: self.next_tick_order.clone(),
                commands: Mutex::default(),
                structure_root: self.save.root().to_owned(),
                structures: Default::default(),
                debug: Arc::default(),
                entity_events: vibration::EntityEvents::default(),
                events,
                physics: Default::default(),
                owner: Arc::downgrade(&self.live),
            };
            simulation.set_redstone_implementation(alternate_current::startup(self.save.root()));
            if self.redstone_experiments {
                simulation.enable_redstone_experiments();
            }
            let _ = self.circuit.set(simulation);
        }
    }

    /// Use the powered shape for the player's collision check. The owner
    /// verifies this preview again before accepting the transaction.
    pub(in crate::play) fn trapdoor_placement(
        &self,
        view: &View,
        pos: Pos,
        state: BlockState,
    ) -> Option<BlockState> {
        let power = self.circuit.get()?;
        let read = |p: Pos| {
            if !(-64..320).contains(&p[1]) {
                return power.registry.default_block_state("minecraft:air");
            }
            power.registry.block_id(&view.block(p)?)
        };
        let analog = |p| view.chunk(chunk(p))?.comparator_output(p).ok();
        let on = power.signals(&read, &analog).powered_at(pos)?;
        let base = power
            .registry
            .block_state(power.registry.block_id(&state)?)?;
        Some(power.state(trapdoor::signal(&power.registry, base, on)))
    }

    /// The collision check sees the powered and wall-dependent preview.
    /// Simulation::placement repeats both reads before the edit is staged.
    pub(in crate::play) fn gate_placement(
        &self,
        view: &View,
        pos: Pos,
        name: &str,
        yaw: f32,
    ) -> Option<BlockState> {
        let power = self.circuit.get()?;
        let read = |p: Pos| {
            if !(-64..320).contains(&p[1]) {
                return power.registry.default_block_state("minecraft:air");
            }
            power.registry.block_id(&view.block(p)?)
        };
        let analog = |p| view.chunk(chunk(p))?.comparator_output(p).ok();
        let id = gate::placement(&power.signals(&read, &analog), pos, name, yaw)?;
        Some(power.state(id))
    }

    pub(in crate::play) fn use_switch(
        &self,
        view: &View,
        pos: Pos,
        expected: &BlockState,
        player: i32,
        yaw: f32,
    ) -> io::Result<SwitchUse> {
        let Some(power) = self.circuit.get() else {
            return Ok(SwitchUse::Stale);
        };
        let Some(id) = power.registry.block_id(expected) else {
            return Ok(SwitchUse::Stale);
        };
        if !visible(view.center, chunk(pos)) {
            return Ok(SwitchUse::Stale);
        }
        let circuits = self.circuit.clone();
        let ground = self.ground.clone();
        self.call(view.center, move |chunks| {
            let power = circuits.get().unwrap();
            if power.read(chunks, pos) != Some(id)
                || chunks[&chunk(pos)].writing.strong_count() != 0
            {
                return Ok(SwitchUse::Stale);
            }
            let state = power.registry.block_state(id).unwrap();
            let Some(ground) = ground.get() else {
                return Ok(SwitchUse::Stale);
            };
            match kind(&state.name) {
                Kind::Note => {
                    let next = crate::redstone::music::tune(&power.registry, state);
                    power.write(chunks.get_mut(&chunk(pos)).unwrap(), pos, next)?;
                    power.notify(chunks, ground, pos, Some(id))?;
                    power.emit_note(chunks, pos, Some(player));
                }
                Kind::Daylight => {
                    if !power.invert_detector(chunks, ground, pos, state, player)? {
                        return Ok(SwitchUse::Stale);
                    }
                }
                Kind::Wire => {
                    let new = power
                        .signals(&|p| power.read(chunks, p), &power.preview(chunks))
                        .shape(pos, id, true, false);
                    if new == id {
                        return Ok(SwitchUse::Pass);
                    }
                    power.write(chunks.get_mut(&chunk(pos)).unwrap(), pos, new)?;
                    power.notify(chunks, ground, pos, Some(id))?;
                }
                Kind::Repeater => {
                    let next = repeater::cycle(&power.registry, state);
                    power.write(chunks.get_mut(&chunk(pos)).unwrap(), pos, next)?;
                    power.notify(chunks, ground, pos, Some(id))?;
                }
                Kind::Button(_) | Kind::Lever => {
                    if power.apply(chunks, ground, &[Action::Use(pos)], Some(player))? {
                        // An event veto leaves the client prediction stale.
                        return Ok(SwitchUse::Stale);
                    }
                }
                Kind::Trapdoor if !trapdoor::by_hand(state) => return Ok(SwitchUse::Pass),
                Kind::Door if !door::by_hand(state) => return Ok(SwitchUse::Pass),
                Kind::Door => {
                    let read = |p| power.read(chunks, p);
                    if door::pair(&power.signals(&read, &power.preview(chunks)), pos).is_none() {
                        return Ok(SwitchUse::Stale);
                    }
                    power.apply(chunks, ground, &[Action::Use(pos)], Some(player))?;
                }
                Kind::Gate => {
                    let action = Action::UseGate(pos, gate::heading(yaw));
                    power.apply(chunks, ground, &[action], Some(player))?;
                }
                Kind::Comparator | Kind::Trapdoor => {
                    power.apply(chunks, ground, &[Action::Use(pos)], Some(player))?;
                }
                _ => return Ok(SwitchUse::Pass),
            }
            Ok(SwitchUse::Consumed)
        })?
    }
}

impl Simulation {
    pub(super) fn allows_chunk(&self, loaded: &Loaded) -> bool {
        !loaded.copied || self.in_place_java
    }

    fn emit_note(&self, chunks: &mut Chunks, pos: Pos, player: Option<i32>) {
        use crate::redstone::{music, offset};

        const RECORDS: u8 = 2;
        if !self.in_place_java || self.mobs.upgrade().is_some_and(|mobs| mobs.get().is_some()) {
            self.note(chunks, pos, player);
            return;
        }
        // The mob pass normally drains note events alongside piston events.
        let Some(state) = self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
        else {
            return;
        };
        if state.name != music::NOTE {
            return;
        }
        let instrument = music::instrument(state);
        let loaded = &chunks[&chunk(pos)];
        let name = if instrument == music::CUSTOM_HEAD {
            loaded.chunk.read().unwrap().note_sound(offset(pos, 1))
        } else {
            music::sound(instrument)
        };
        let Some(sound) = name.and_then(|name| self.registry.id("minecraft:sound_event", &name))
        else {
            return;
        };
        let pitch = if instrument < music::HEAD {
            if !self
                .read(chunks, offset(pos, 1))
                .and_then(|id| self.registry.block_metadata(id))
                .is_some_and(|metadata| metadata.is_air)
            {
                return;
            }
            let note = state
                .pairs()
                .find(|(key, _)| *key == "note")
                .and_then(|(_, value)| value.parse::<u8>().ok())
                .unwrap_or_default();
            2f64.powf((f64::from(note) - 12.) / 12.) as f32
        } else {
            1.
        };
        let center = pos.map(|n| f64::from(n) + 0.5);
        loaded
            .effects
            .sound_at(center, sound, RECORDS, 3., pitch, None);
        loaded
            .effects
            .block_event(&self.registry, pos, music::NOTE, 0, 0);
    }

    pub(super) fn enable_redstone_experiments(&self) {
        let mut implementation = self.redstone_implementation.write().unwrap();
        if *implementation == RedstoneImplementation::Vanilla {
            *implementation = RedstoneImplementation::Experimental;
        }
    }

    pub(super) fn set_redstone_implementation(&self, implementation: RedstoneImplementation) {
        *self.redstone_implementation.write().unwrap() = implementation;
    }

    /// TRIGGER_BLOCK uses a null player. An unpowered gate toggles in
    /// place, without the reversal used when opening against a player.
    pub(super) fn wind_switch(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        state: &crate::registry::BlockState,
    ) -> io::Result<()> {
        let action = match kind(&state.name) {
            Kind::Lever => Action::Use(pos),
            _ if crate::redstone::powered(state) => return Ok(()),
            Kind::Button(_) => Action::Use(pos),
            Kind::Trapdoor if trapdoor::by_hand(state) => Action::Use(pos),
            Kind::Door if door::by_hand(state) && !door::upper(state) => Action::Use(pos),
            Kind::Gate => Action::UseGate(pos, crate::redstone::direction(state)),
            _ => return Ok(()),
        };
        self.apply(chunks, ground, &[action], None)?;
        Ok(())
    }

    /// TargetHitEvent runs for every accepted hit. The scheduled-tick
    /// check then suppresses both BlockRedstoneEvent and pulse extension.
    pub(super) fn target_hit(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        strength: u8,
    ) -> io::Result<bool> {
        self.hit_target(chunks, ground, pos, Action::TargetHit(pos, strength))
    }

    pub(super) fn arrow_hit(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        strength: u8,
    ) -> io::Result<bool> {
        self.hit_target(chunks, ground, pos, Action::ArrowHit(pos, strength))
    }

    fn hit_target(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        action: Action,
    ) -> io::Result<bool> {
        if chunks[&chunk(pos)].has_scheduled_tick(pos, "minecraft:target")? {
            return Ok(false);
        }
        self.apply(chunks, ground, &[action], None)?;
        Ok(true)
    }

    pub(super) fn lightning_strike(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
    ) -> io::Result<()> {
        let key = chunk(pos);
        if !chunks.get(&key).is_some_and(|loaded| {
            loaded.editable && self.allows_chunk(loaded) && loaded.writing.strong_count() == 0
        }) || !self.owner.upgrade().is_some_and(|live| live.owns(key))
        {
            return Ok(());
        }
        let Some(state) = self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
            .filter(|s| kind(&s.name) == Kind::LightningRod)
        else {
            return Ok(());
        };
        // Direction.Axis is ordered X, Y, Z. The level event carries the
        // ordinal even if the strike found an already powered rod.
        let axis = [1, 2, 0][crate::redstone::direction(state) / 2];
        if !self.apply(chunks, ground, &[Action::LightningStrike(pos)], None)? {
            chunks[&key].effects.level_event_data(pos, 3002, axis);
        }
        Ok(())
    }

    fn read(&self, chunks: &Chunks, [x, y, z]: Pos) -> Option<u32> {
        if !(-64..320).contains(&y) {
            return self.registry.default_block_state("minecraft:air");
        }
        let loaded = chunks
            .get(&chunk([x, y, z]))
            .filter(|c| c.editable && self.allows_chunk(c))?;
        self.registry
            .block_id(loaded.chunk.read().unwrap().block(x, y, z)?)
    }

    // A read-only owner preview must not unpack loot while consulting
    // adjacent power. Live handles stay local to their owning chunk.
    fn preview<'a>(&'a self, chunks: &'a Chunks) -> impl Analog + 'a {
        struct Preview<'a>(&'a Simulation, &'a Chunks);
        impl Analog for Preview<'_> {
            fn block(&self, pos: Pos) -> Option<u8> {
                self.0.analog(self.1, pos, None)
            }
            fn playing(&self, pos: Pos) -> Option<bool> {
                self.0.playing(self.1, pos)
            }
            fn openers(&self, pos: Pos) -> u8 {
                super::openers::power(self.1, pos)
            }
        }
        Preview(self, chunks)
    }

    pub(super) fn supply_at(&self, chunks: &Chunks, pos: Pos) -> Option<bool> {
        self.signals(&|p| self.read(chunks, p), &self.preview(chunks))
            .powered_at(pos)
    }

    fn sample_structure(&self, chunks: &mut Chunks, pos: Pos) -> io::Result<()> {
        use crate::chunk::operator::STRUCTURE;
        use crate::nbt::Tag;

        let Some(live) = self.owner.upgrade() else {
            return Ok(());
        };
        let Some(powered) = self.supply_at(chunks, pos) else {
            return Ok(());
        };
        let key = chunk(pos);
        let Some(loaded) = chunks
            .get_mut(&key)
            .filter(|chunk| live.owns(key) && chunk.editable && self.allows_chunk(chunk))
        else {
            return Ok(());
        };
        if loaded.writing.strong_count() != 0 {
            if !loaded.circuit.deferred.contains(&pos) {
                loaded.circuit.deferred.push(pos);
            }
            return Ok(());
        }
        let [x, y, z] = pos;
        let fields = {
            let mut snapshot = loaded.chunk.write().unwrap();
            if !snapshot
                .block(x, y, z)
                .is_some_and(|state| *state.name() == STRUCTURE)
            {
                return Ok(());
            }
            let Ok(record) = snapshot.tile_record(pos, STRUCTURE) else {
                return Ok(());
            };
            if matches!(record.get("powered"), Some(Tag::Byte(value)) if *value != 0) == powered {
                return Ok(());
            }
            let mut fields = record.clone();
            fields.insert("powered", Tag::Byte(i8::from(powered)));
            Arc::make_mut(&mut snapshot).replace_tile_record(pos, STRUCTURE, fields.clone())?;
            fields
        };
        self.dirty.mark(key, loaded);
        if powered {
            let mobs = self.mobs.upgrade();
            if let Err(error) = operator::trigger_structure(
                chunks,
                &live,
                &self.dimension.build_range(),
                &self.dirty,
                &self.structure_root,
                &self.structures,
                pos,
                &fields,
                mobs.as_ref().and_then(|holder| holder.get()),
            ) {
                eprintln!("Structure block at {pos:?} could not activate: {error}");
            }
        }
        Ok(())
    }

    fn signals<'a>(
        &'a self,
        read: &'a dyn Fn(Pos) -> Option<u32>,
        analog: &'a dyn Analog,
    ) -> Signals<'a> {
        Signals {
            registry: &self.registry,
            read,
            analog,
            disabled: self.signals_disabled(),
        }
    }

    fn signals_disabled(&self) -> bool {
        self.reload.get(self.disabled, |s| s.disable_signals)
    }

    fn frame(&self, pos: Pos, face: usize) -> Option<u8> {
        self.mobs.upgrade()?.get()?.frame_output(pos, face)
    }

    pub(super) fn placement(
        &self,
        chunks: &Chunks,
        pos: Pos,
        state: BlockState,
    ) -> Option<BlockState> {
        let name = state.name().to_string_lossy();
        if fence::supports(&name) {
            // The collision preview depends on each arm. Reject a stale
            // preview before publishing the listener event or spending items.
            let old = self.registry.block_metadata(self.read(chunks, pos)?)?;
            let wet = self.registry.fluid_state(old.fluid_state)?.name == "minecraft:water";
            let expected = fence::placement(&self.registry, &name, wet, |d| {
                self.read(chunks, crate::redstone::offset(pos, d))
            })?;
            return (self.registry.block_id(&state)? == self.registry.block_id(&expected)?)
                .then_some(state);
        }
        if name == crate::redstone::sulfur::ID {
            let read = |p| self.read(chunks, p);
            let analog = self.preview(chunks);
            let current = self.registry.block_state(self.registry.block_id(&state)?)?;
            return self
                .signals(&read, &analog)
                .sulfur_shape(pos, current)
                .map(|id| self.state(id));
        }
        let ty = kind(&name);
        if matches!(ty, Kind::Other | Kind::Block | Kind::Bulb) {
            return Some(state);
        }
        let id = self.registry.block_id(&state)?;
        let read = |p| self.read(chunks, p);
        // This is a preview on the old snapshot, before the placement
        // event or write token. It must never unpack a container.
        let analog = self.preview(chunks);
        let view = self.signals(&read, &analog);
        if view.supported(pos, self.registry.block_state(id)?) != Some(true) {
            return None;
        }
        let id = match ty {
            Kind::Note => view.note_shape(pos, self.registry.block_state(id)?)?,
            Kind::Skull => view.skull_placement(pos, self.registry.block_state(id)?)?,
            // On placement from a different block, TargetBlock discards
            // inherited power unless an earlier release is still queued.
            Kind::Target
                if self.registry.block_state(read(pos)?)?.name != "minecraft:target"
                    && !chunks
                        .get(&chunk(pos))?
                        .has_scheduled_tick(pos, "minecraft:target")
                        .ok()? =>
            {
                self.registry.default_block_state("minecraft:target")?
            }
            Kind::Sensor
                if self.registry.block_state(read(pos)?)?.name != name
                    && !chunks
                        .get(&chunk(pos))?
                        .has_scheduled_tick(pos, &name)
                        .ok()? =>
            {
                return Some(state.with_property("power", "0"));
            }
            Kind::Wire => view.shape(pos, id, false, true),
            Kind::WoodenShelf => {
                let powered = view.powered_at(pos)?;
                return Some(
                    state.with_property("powered", if powered { "true" } else { "false" }),
                );
            }
            Kind::Crafter => {
                let triggered = view.powered_at(pos)?;
                return Some(
                    self.state(id)
                        .with_property("triggered", if triggered { "true" } else { "false" }),
                );
            }
            Kind::Tripwire => crate::redstone::tripwire::refresh(&view, pos, id),
            Kind::Repeater => repeater::shape(&view, pos, self.registry.block_state(id)?)?,
            Kind::Gate => {
                return gate::matches_placement(&view, pos, self.registry.block_state(id)?)
                    .then_some(state);
            }
            Kind::Trapdoor => {
                let expected = trapdoor::signal(
                    &self.registry,
                    self.registry.block_state(id)?,
                    view.powered_at(pos)?,
                );
                return (expected == id).then_some(state);
            }
            Kind::Lamp => {
                crate::redstone::receiver(&self.registry, id, view.best(pos, true) > 0, false).0
            }
            Kind::Hopper => {
                crate::redstone::receiver(&self.registry, id, view.powered_at(pos)?, false).0
            }
            _ => return Some(state),
        };
        Some(self.state(id))
    }

    pub(super) fn placed(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        state: &BlockState,
    ) -> io::Result<()> {
        let name = state.name().to_string_lossy();
        if kind(&name) == Kind::Hook {
            self.apply(chunks, ground, &[Action::PlaceHook(pos)], None)?;
            return Ok(());
        }
        if kind(&name) == Kind::Crafter {
            if state.property("triggered").is_some_and(|v| *v == "true") {
                chunks
                    .get_mut(&chunk(pos))
                    .unwrap()
                    .schedule(pos, &name, 4, 0, self)?;
            }
            self.apply(chunks, ground, &[Action::Recheck(pos)], None)?;
            return Ok(());
        }
        if matches!(kind(&name), Kind::Repeater | Kind::Comparator) {
            return self.placed_diode(chunks, pos);
        }
        // A neighboring chunk can tick while the placement waits for disk.
        // During that interval its updates see the old block at this position.
        if fence::supports(&name)
            || matches!(
                kind(&name),
                Kind::Door | Kind::Gate | Kind::Trapdoor | Kind::Tripwire | Kind::Piston
            )
        {
            self.apply(chunks, ground, &[Action::Recheck(pos)], None)?;
        }
        Ok(())
    }

    // Only an item placement calls setPlacedBy. Loading a chunk or using
    // a command to write a block state must not start the one-tick pulse.
    pub(super) fn placed_diode(&self, chunks: &mut Chunks, pos: Pos) -> io::Result<()> {
        let Some(state) = self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
        else {
            return Ok(());
        };
        let changes = analog::Changes::default();
        let read = |p| self.read(chunks, p);
        let analog = |p| self.analog(chunks, p, Some(&changes));
        let inputs = AnalogInputs {
            block: &analog,
            frame: &|p, face| self.frame(p, face),
            openers: &|p| super::openers::power(chunks, p),
            playing: &|p| self.playing(chunks, p),
        };
        let view = self.signals(&read, &inputs);
        let request = match kind(&state.name) {
            Kind::Repeater => repeater::placement_schedule(&view, pos, state),
            Kind::Comparator => comparator::placement_schedule(&view, pos, state),
            _ => None,
        };
        // LootTable.fill calls setChanged before setPlacedBy can enqueue
        // its one-tick request. The normal comparator neighbor check takes
        // precedence and the owner flushes it before returning the commit.
        if !changes.finish(chunks)?
            && let Some((delay, priority)) = request
        {
            chunks.get_mut(&chunk(pos)).unwrap().schedule(
                pos,
                &state.name,
                delay,
                priority,
                self,
            )?;
        }
        Ok(())
    }

    fn state(&self, id: u32) -> BlockState {
        let s = self.registry.block_state(id).unwrap();
        s.pairs()
            .fold(BlockState::new(s.name.as_str()), |v, (k, w)| {
                v.with_property(k, w)
            })
    }

    fn write(&self, loaded: &mut Loaded, pos: Pos, id: u32) -> io::Result<()> {
        let [x, y, z] = pos;
        let new = self.state(id);
        let old = {
            let mut snapshot = loaded.chunk.write().unwrap();
            let data = Arc::make_mut(&mut snapshot);
            if *new.name() == crate::redstone::sulfur::ID {
                if !self.allows_chunk(loaded) || data.potent_sulfur(pos).is_err() {
                    return Ok(());
                }
                if new
                    .property(crate::redstone::sulfur::PROPERTY)
                    .is_some_and(|v| *v == "dormant")
                    && !data
                        .block(x, y, z)
                        .and_then(|s| s.property(crate::redstone::sulfur::PROPERTY))
                        .is_some_and(|v| *v == "dormant" || *v == "erupting")
                {
                    data.set_sulfur_countdown(pos, -1)?;
                }
            }
            if *new.name() == crate::chunk::CRAFTER {
                if !self.allows_chunk(loaded) {
                    return Ok(());
                }
                let Ok(mut crafter) = data.crafter(pos, &self.registry) else {
                    return Ok(());
                };
                crafter.triggered = new.property("triggered").is_some_and(|v| *v == "true");
                data.set_crafter(pos, &crafter, &self.registry)?;
            }
            if *new.name() != "minecraft:comparator"
                && data
                    .block(x, y, z)
                    .is_some_and(|state| *state.name() == "minecraft:comparator")
            {
                data.remove_comparator(pos)?;
            }
            data.set_block(x, y, z, new.clone())
                .map_err(io::Error::other)?
        };
        // The chain already sends shape updates in transition order. Do
        // not queue another observer input when publishing its final state.
        loaded.broadcast(pos, &old, &new, false);
        self.dirty.mark(chunk(pos), loaded);
        Ok(())
    }

    pub(super) fn notify(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        at: Pos,
        old: Option<u32>,
    ) -> io::Result<()> {
        let Some(current) = self.read(chunks, at) else {
            return Ok(());
        };
        if old != Some(current)
            && self
                .registry
                .block_state(current)
                .is_some_and(|s| s.name == crate::redstone::sulfur::ID)
        {
            self.sulfur_started(chunks, at, current);
        }
        // ComposterBlock.onPlace also runs for a directly placed level 7.
        if old != Some(current)
            && self.registry.block_state(current).is_some_and(|state| {
                state.name == crate::hopper::compost::ID
                    && state
                        .pairs()
                        .any(|(key, value)| key == "level" && value == "7")
            })
        {
            chunks.get_mut(&chunk(at)).unwrap().schedule(
                at,
                crate::hopper::compost::ID,
                20,
                0,
                self,
            )?;
        }
        let observer = |id: &u32| {
            self.registry
                .block_state(*id)
                .is_some_and(|state| kind(&state.name) == Kind::Observer)
        };
        let powered = |id| crate::redstone::powered(self.registry.block_state(id).unwrap());
        let changed = Action::Changed(at, old);
        // onPlace and affectNeighborsAfterRemoval only apply when the
        // block type changes. hasScheduledTick excludes collected ticks.
        match (old.filter(observer), observer(&current)) {
            (Some(id), false)
                if powered(id)
                    && chunks[&chunk(at)].has_scheduled_tick(at, "minecraft:observer")? =>
            {
                self.apply(
                    chunks,
                    ground,
                    &[Action::ObserverFront(at, id), changed],
                    None,
                )?;
            }
            (None, true)
                if powered(current)
                    && !chunks[&chunk(at)].has_scheduled_tick(at, "minecraft:observer")? =>
            {
                let front = Action::ObserverFront(at, current);
                let actions = [front, changed];
                let removed_wire = old.is_some_and(|id| self.wire_power(id).is_some())
                    && matches!(
                        *self.redstone_implementation.read().unwrap(),
                        RedstoneImplementation::AlternateCurrent(_)
                            | RedstoneImplementation::Experimental
                    );
                self.apply(
                    chunks,
                    ground,
                    &actions[..if removed_wire { 2 } else { 1 }],
                    None,
                )?;
            }
            _ => {
                self.apply(chunks, ground, &[changed], None)?;
            }
        }
        // DetectorRailBlock checks immediately when placed beneath a cart,
        // including a placement by a command. Do not repoll on shape edits.
        let detector = |id| {
            self.registry
                .block_state(id)
                .is_some_and(|s| s.name == crate::redstone::rail::DETECTOR)
        };
        if detector(current)
            && !old.is_some_and(detector)
            && self.allows_chunk(&chunks[&chunk(at)])
            && let Some(sim) = self.mobs.upgrade()
            && let Some(sim) = sim.get()
        {
            self.apply(
                chunks,
                ground,
                &[Action::Detector(at, sim.rail_cart(at))],
                None,
            )?;
        }
        Ok(())
    }

    /// ItemFrame.setItem and setRotation notify comparators, without a
    /// block shape change or observer pulse.
    pub(super) fn frame_changed(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
    ) -> io::Result<()> {
        self.apply(chunks, ground, &[Action::Analog(pos)], None)?;
        Ok(())
    }

    /// Called after publishing a changed page on its owner. setChanged
    /// reaches comparators before signalPageChange attempts a rising edge.
    pub(super) fn lectern_page_changed(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
    ) -> io::Result<()> {
        let key = chunk(pos);
        if !chunks.get(&key).is_some_and(|loaded| {
            loaded.editable && self.allows_chunk(loaded) && loaded.writing.strong_count() == 0
        }) || !self
            .read(chunks, pos)
            .and_then(|id| self.registry.block_state(id))
            .is_some_and(|s| {
                s.name == crate::chunk::LECTERN
                    && s.pairs().any(|pair| pair == ("has_book", "true"))
            })
        {
            return Err(invalid("expected an active lectern with a book"));
        }
        self.apply(
            chunks,
            ground,
            &[Action::Analog(pos), Action::Use(pos)],
            None,
        )?;
        chunks[&key].effects.level_event(pos, 1043);
        Ok(())
    }

    // A listener can query its block and neighbours. Overlay all earlier
    // contributions in this chunk before calling it, without holding the
    // published snapshot lock or making unfinished changes visible to peers.
    fn dispatch(&self, chunks: &Chunks, batch: &Batch, pos: Pos, old: u8, new: u8) -> i32 {
        let Some(events) = &self.events else {
            return i32::from(new);
        };
        let Some(owner) = self.owner.upgrade() else {
            return i32::from(old);
        };
        let key = chunk(pos);
        let mut snapshot = chunks[&key].chunk.read().unwrap().clone();
        for (&p, &value) in &batch.outputs {
            if chunk(p) == key
                && Arc::make_mut(&mut snapshot)
                    .set_comparator_output(p, value)
                    .is_err()
            {
                return i32::from(old);
            }
        }
        for (&p @ [x, y, z], &id) in &batch.states {
            if chunk(p) == key
                && Arc::make_mut(&mut snapshot)
                    .set_block(x, y, z, self.state(id))
                    .is_err()
            {
                return i32::from(old);
            }
        }
        events(RedstoneEvent {
            pos,
            owner,
            old_current: i32::from(old),
            new_current: i32::from(new),
            chunk: snapshot,
        })
    }

    fn dispatch_physics(
        &self,
        chunks: &Chunks,
        batch: &Batch,
        pos: Pos,
        source: Pos,
        state: u32,
    ) -> bool {
        let (Some(events), Some(owner)) = (self.physics.get(), self.owner.upgrade()) else {
            return true;
        };
        let target = chunk(pos);
        if !self.dimension.build_range().contains(&pos[1])
            || !owner.owns(target)
            || !chunks
                .get(&target)
                .is_some_and(|loaded| loaded.editable && self.allows_chunk(loaded))
        {
            return true;
        }
        let mut snapshots = HashMap::new();
        for key in [target, chunk(source)] {
            if !snapshots.contains_key(&key)
                && owner.owns(key)
                && let Some(loaded) = chunks.get(&key)
            {
                let mut snapshot = loaded.chunk.read().unwrap().clone();
                for (&p @ [x, y, z], &id) in &batch.states {
                    if chunk(p) == key {
                        let _ = Arc::make_mut(&mut snapshot).set_block(x, y, z, self.state(id));
                    }
                }
                snapshots.insert(key, snapshot);
            }
        }
        events(crate::play::BlockPhysicsUpdate {
            pos,
            source,
            state: batch
                .states
                .get(&pos)
                .copied()
                .or_else(|| self.read(chunks, pos))
                .unwrap_or(state),
            owner,
            chunks: snapshots,
        })
    }

    fn apply(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        actions: &[Action],
        player: Option<i32>,
    ) -> io::Result<bool> {
        self.apply_contact(chunks, ground, actions, player, None)
    }

    fn apply_contact(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        actions: &[Action],
        player: Option<i32>,
        contact: Option<(&mobs::Simulation, &crate::play::PlateEntity)>,
    ) -> io::Result<bool> {
        let implementation = *self.redstone_implementation.read().unwrap();
        match implementation {
            RedstoneImplementation::Vanilla | RedstoneImplementation::Eigencraft => {
                self.apply_batch(chunks, ground, actions, player, contact, None)
            }
            RedstoneImplementation::Experimental | RedstoneImplementation::AlternateCurrent(_) => {
                alternate_current::apply(
                    self,
                    chunks,
                    ground,
                    actions,
                    player,
                    contact,
                    implementation,
                )
            }
        }
    }

    fn apply_batch(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        actions: &[Action],
        player: Option<i32>,
        contact: Option<(&mobs::Simulation, &crate::play::PlateEntity)>,
        mut wire_changes: Option<&mut Vec<alternate_current::BlockChange>>,
    ) -> io::Result<bool> {
        // Keep listener invocations behind staged writes. A neighboring
        // transaction can pin the whole chunk, including untouched blocks.
        let alternate = wire_changes.is_some();
        let no_java_mobs =
            self.in_place_java && !self.mobs.upgrade().is_some_and(|mobs| mobs.get().is_some());
        let mut blocked = Vec::new();
        let cache = RefCell::new(HashMap::new());
        let command_inputs = RefCell::new(Vec::new());
        let structure_inputs = RefCell::new(Vec::new());
        let read = |p: Pos| {
            *cache.borrow_mut().entry(p).or_insert_with(|| {
                if alternate && !self.dimension.build_range().contains(&p[1]) {
                    self.registry.default_block_state("minecraft:air")
                } else {
                    let id = self.read(chunks, p)?;
                    let state = self.registry.block_state(id)?;
                    if state.name == crate::chunk::operator::STRUCTURE {
                        structure_inputs.borrow_mut().push(p);
                    }
                    if command_block::named(&state.name) {
                        command_inputs.borrow_mut().push(p);
                        // The signal graph recognizes barrels as solid analog sources.
                        // Project only its read view, keeping the actual state for edits.
                        self.registry
                            .default_block_state("minecraft:barrel")
                            .or(Some(id))
                    } else {
                        Some(id)
                    }
                }
            })
        };
        let analog_cache = RefCell::new(HashMap::new());
        let changes = analog::Changes::default();
        let analog = |p| {
            *analog_cache
                .borrow_mut()
                .entry(p)
                .or_insert_with(|| self.analog(chunks, p, Some(&changes)))
        };
        let inputs = AnalogInputs {
            block: &analog,
            frame: &|p, face| self.frame(p, face),
            openers: &|p| super::openers::power(chunks, p),
            playing: &|p| self.playing(chunks, p),
        };
        let view = self.signals(&read, &inputs);
        let mut handler =
            |snapshot: &Batch, p, old, new| self.dispatch(chunks, snapshot, p, old, new);
        // Don't expose part of a pulse while another transaction owns
        // a possible destination. The switch itself remains interactive.
        let wait = match actions {
            [Action::Use(pos) | Action::UseGate(pos, _)] => {
                chunks.iter().find_map(|(&key, loaded)| {
                    (loaded.writing.strong_count() != 0 && visible(chunk(*pos), key))
                        .then_some((key, *pos))
                })
            }
            _ => None,
        };
        let limit = if wait.is_some() { 0 } else { self.limit };
        let notify = |pos| self.debug.neighbor(pos);
        let debug = self
            .debug
            .neighbors_enabled()
            .then_some(&notify as &dyn Fn(Pos));
        let sampled_physics = RefCell::new(HashMap::new());
        let physics = |batch: &Batch, pos, source, state| {
            let allowed = self.dispatch_physics(chunks, batch, pos, source, state);
            if command_inputs.borrow().contains(&pos) || structure_inputs.borrow().contains(&pos) {
                let mut sampled = sampled_physics.borrow_mut();
                let received_update = sampled.entry(pos).or_insert(false);
                *received_update |= allowed;
            }
            allowed
        };
        let physics = self
            .physics
            .get()
            .map(|_| &physics as &crate::redstone::chain::Physics<'_>);
        let mut writable = |p| {
            let loaded = &chunks[&chunk(p)];
            if alternate && read(p).is_some_and(|id| self.wire_power(id).is_some()) {
                // The chain can still evaluate wire output for devices.
                // Only the owner-side wire handler changes wire current.
                return false;
            }
            if read(p)
                .and_then(|id| self.registry.block_state(id))
                .is_some_and(|s| match kind(&s.name) {
                    Kind::Piston | Kind::Head | Kind::Crafter => {
                        !self.allows_chunk(loaded) || no_java_mobs
                    }
                    Kind::Rail | Kind::Tripwire | Kind::Hook | Kind::WoodenShelf => {
                        !self.allows_chunk(loaded)
                    }
                    _ => false,
                })
            {
                return false;
            }
            if loaded.writing.strong_count() != 0 {
                blocked.push(p);
                false
            } else {
                true
            }
        };
        let mut batch =
            view.propagate_observed(actions, limit, &mut handler, debug, physics, &mut writable);
        changes.finish(chunks)?;
        if let Some((key, pos)) = wait {
            // Resume the wire notification with the rest of the switch pulse.
            wire_changes = None;
            let resume = &mut chunks.get_mut(&key).unwrap().circuit.resume;
            if batch.resume {
                resume.push(Action::Resume(pos));
            } else if batch.states.contains_key(&pos) {
                // A comparator mode change can survive a power veto.
                resume.push(Action::Shape(pos));
            }
        }
        // A non-powered change such as loss of a mount has no signal
        // callback but still cannot overwrite a pending publication.
        for &p in batch.states.keys() {
            if chunks[&chunk(p)].writing.strong_count() != 0 {
                blocked.push(p);
            }
        }
        if !blocked.is_empty() {
            for p in blocked {
                let queue = &mut chunks.get_mut(&chunk(p)).unwrap().circuit.deferred;
                if !queue.contains(&p) {
                    queue.push(p);
                }
            }
        }
        // The plugin sees every transition. A subscriber needs one final
        // block state per position, in first-write order, before its ACK.
        let mut supports = Vec::new();
        for effect in batch.effects {
            match effect {
                Effect::Set(pos, _) => {
                    let Some(id) = batch.states.remove(&pos) else {
                        continue;
                    };
                    if chunks[&chunk(pos)].writing.strong_count() != 0 {
                        continue;
                    }
                    let Some(before) = self.read(chunks, pos) else {
                        continue;
                    };
                    if before == id {
                        continue;
                    }
                    let old = self.registry.block_state(before).unwrap();
                    if kind(&old.name) == Kind::Bell
                        && self.registry.block_metadata(id).unwrap().is_air
                    {
                        // Validate the entity before granting a support-loss
                        // drop. A named or foreign record stays untouched.
                        let [x, y, z] = pos;
                        let mut next = chunks[&chunk(pos)].chunk.read().unwrap().clone();
                        if Arc::make_mut(&mut next).remove_bell(pos).is_err() {
                            continue;
                        }
                        let air = self.state(id);
                        let previous = Arc::make_mut(&mut next)
                            .set_block(x, y, z, air.clone())
                            .map_err(io::Error::other)?;
                        if self.time.as_ref().is_none_or(|t| t.rules().block_drops) {
                            ground.publish(ground.prepare(
                                chunks,
                                ground::Source::Block(pos),
                                vec![Item::new("minecraft:bell", 1)?],
                            )?);
                        }
                        let loaded = chunks.get_mut(&chunk(pos)).unwrap();
                        *loaded.chunk.write().unwrap() = next;
                        loaded.broadcast(pos, &previous, &air, false);
                        self.dirty.mark(chunk(pos), loaded);
                        supports.push((pos, before));
                        continue;
                    }
                    if kind(&old.name) == Kind::Door {
                        let other =
                            self.write_door(chunks, ground, pos, old, id, &mut batch.states)?;
                        if self.registry.block_metadata(id).unwrap().is_air {
                            supports.push((pos, before));
                            supports.extend(other);
                        }
                        continue;
                    }
                    if (self.registry.block_metadata(id).unwrap().is_air
                        || kind(&old.name) == Kind::Rail
                            && self
                                .registry
                                .block_state(id)
                                .is_some_and(|s| s.name == "minecraft:water"))
                        && kind(&old.name) != Kind::Head
                        && self.time.as_ref().is_none_or(|t| t.rules().block_drops)
                    {
                        let item = match kind(&old.name) {
                            Kind::Wire => "redstone",
                            Kind::Torch => "redstone_torch",
                            _ => &old.name,
                        };
                        ground.publish(ground.prepare(
                            chunks,
                            ground::Source::Block(pos),
                            vec![Item::new(item, 1)?],
                        )?);
                    }
                    self.write(chunks.get_mut(&chunk(pos)).unwrap(), pos, id)?;
                    if let Some(changes) = &mut wire_changes
                        && self.read(chunks, pos) == Some(id)
                    {
                        changes.push(alternate_current::BlockChange::State(pos, Some(before), id));
                    }
                    if old.name == crate::redstone::sulfur::ID && self.read(chunks, pos) == Some(id)
                    {
                        self.sulfur_started(chunks, pos, id);
                    }
                    if kind(&old.name) == Kind::Trapdoor {
                        supports.push((pos, before));
                    }
                }
                Effect::Output(pos, value) => {
                    let loaded = chunks.get_mut(&chunk(pos)).unwrap();
                    if loaded.writing.strong_count() != 0 {
                        if !loaded.circuit.deferred.contains(&pos) {
                            loaded.circuit.deferred.push(pos);
                        }
                        continue;
                    }
                    let mut snapshot = loaded.chunk.write().unwrap();
                    Arc::make_mut(&mut snapshot).set_comparator_output(pos, value)?;
                    drop(snapshot);
                    self.dirty.mark(chunk(pos), loaded);
                    if let Some(changes) = &mut wire_changes {
                        changes.push(alternate_current::BlockChange::Output(pos));
                    }
                }
                Effect::Schedule(pos, delay, priority) => {
                    let loaded = chunks.get_mut(&chunk(pos)).unwrap();
                    let [x, y, z] = pos;
                    let current = loaded.chunk.read().unwrap().clone();
                    if loaded.writing.strong_count() != 0 {
                        if let Some(id) = current
                            .block(x, y, z)
                            .filter(|s| *s.name() == "minecraft:observer")
                            .and_then(|s| self.registry.block_id(s))
                        {
                            // Preserve this observer's input, not a pulse for
                            // whichever circuit later replaces it. An existing
                            // tick already covered the change at arrival time.
                            let action = Action::ObserverInput(pos, id);
                            if !loaded.circuit.resume.contains(&action)
                                && !loaded.has_scheduled_tick(pos, "minecraft:observer")?
                            {
                                loaded.circuit.resume.push(action);
                            }
                        } else if !loaded.circuit.deferred.contains(&pos) {
                            loaded.circuit.deferred.push(pos);
                        }
                        continue;
                    }
                    if let Some(state) = current.block(x, y, z) {
                        loaded.schedule(
                            pos,
                            &state.name().to_string_lossy(),
                            delay,
                            priority,
                            self,
                        )?;
                    }
                }
                Effect::Sound(pos, cue) => {
                    let except = if cue.predicted { player } else { None };
                    chunks[&chunk(pos)]
                        .effects
                        .block_sound(pos, cue.id, cue.volume, cue.pitch, except);
                }
                Effect::Piston(pos, id) => self.queue_piston(chunks, pos, id),
                Effect::Bell(pos, face) => {
                    if let Some(mobs) = self.mobs.upgrade()
                        && let Some(sim) = mobs.get()
                    {
                        sim.ring_bell(chunks, pos, face, None, None);
                    }
                }
                Effect::TripwireDetach(pos, id) => {
                    chunks[&chunk(pos)].effects.tripwire_detach(pos, id)
                }
                Effect::TrapdoorSound(pos, id, manual) => {
                    let except = if manual { player } else { None };
                    chunks[&chunk(pos)].effects.trapdoor_sound(pos, id, except);
                }
                Effect::TrapdoorWater(pos) => {
                    let loaded = chunks.get_mut(&chunk(pos)).unwrap();
                    if loaded.writing.strong_count() == 0 {
                        loaded.schedule_trapdoor_water(pos, &self.dirty, &self.next_tick_order)?;
                    } else if !loaded.circuit.resume.contains(&Action::TrapdoorWater(pos)) {
                        loaded.circuit.resume.push(Action::TrapdoorWater(pos));
                    }
                }
            }
        }
        // Capture pulses even when the supply drops again before the next tick.
        let sampled_physics = sampled_physics.into_inner();
        for pos in command_inputs.into_inner() {
            if sampled_physics.get(&pos) != Some(&false) {
                self.sample_command(chunks, pos)?;
            }
        }
        for pos in structure_inputs.into_inner() {
            if sampled_physics.get(&pos) != Some(&false) {
                self.sample_structure(chunks, pos)?;
            }
        }
        for (pos, event, manual) in batch.events {
            if event == crate::redstone::music::PLAY {
                self.emit_note(chunks, pos, None);
            } else if manual && let Some((sim, actor)) = contact {
                self.contact_event(chunks, sim, pos, event, Some(actor));
            } else {
                let actor = if manual { player } else { None };
                self.game_event(chunks, pos.map(|n| f64::from(n) + 0.5), event, actor);
            }
        }
        // A support change can itself notify observers. Finish the original
        // circuit publication before any resulting state is read back.
        for (pos, before) in supports {
            self.support_loss(chunks, ground, pos, before)?;
        }
        // removeBlock can wake adjacent TNT again. Drain notifications on
        // this owner without recursing once per block in a long line.
        if !batch.tnt.is_empty()
            && let Some(mobs) = self.mobs.upgrade()
            && let Some(sim) = mobs.get()
        {
            if let Some(queue) = &mut chunks.priming {
                queue.extend(batch.tnt);
            } else {
                let liquid = self.liquid.upgrade();
                let flow = liquid.as_ref().and_then(|l| l.get());
                chunks.priming = Some(batch.tnt.into());
                let result = (|| -> io::Result<()> {
                    while let Some(pos) = chunks.priming.as_mut().unwrap().pop_front() {
                        sim.prime_tnt(
                            chunks,
                            ground,
                            flow,
                            pos,
                            crate::play::TntAction::Redstone,
                            None,
                        )?;
                    }
                    Ok(())
                })();
                chunks.priming = None;
                result?;
            }
        }
        Ok(batch.veto)
    }

    pub(super) fn support_loss(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        before: u32,
    ) -> io::Result<()> {
        // Earlier callbacks may have restored this block. Compare the saved
        // support with the live state, never with a discarded proposal.
        let (Some(old), Some(new)) = (
            self.registry.block_metadata(before),
            self.read(chunks, pos)
                .and_then(|id| self.registry.block_metadata(id)),
        ) else {
            return Ok(());
        };
        // The supported source types use the legacy solid flag for
        // standing and wall signs. Ceiling support is independent.
        let mut sides = if old.blocks_motion && !new.blocks_motion {
            0b111110
        } else {
            0
        };
        sides |= old.center_support_faces & !new.center_support_faces & 1;
        if sides != 0
            && let Some(live) = self.owner.upgrade()
        {
            // Liquid simulation holds a strong reference back to circuits.
            let liquid = self.liquid.upgrade();
            let updates = signs::Updates {
                live: &live,
                ground,
                dirty: &self.dirty,
                flow: liquid.as_ref().and_then(|sim| sim.get()),
                power: Some(self),
            };
            self.signs.lost(chunks, &updates, pos, sides)?;
        }
        Ok(())
    }

    /// Scheduled edits already follow the owner's dispatch order. Replaying
    /// the sorted container queue later would lose that order.
    pub(super) fn scheduled_shapes(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        positions: impl Iterator<Item = Pos>,
    ) -> io::Result<()> {
        let actions: Vec<_> = positions.map(Action::Shape).collect();
        if !actions.is_empty() {
            self.apply(chunks, ground, &actions, None)?;
        }
        Ok(())
    }

    /// Finish a container publication while its owner still holds the chunks.
    /// Only block state changes reach observers. Slot edits reach comparators.
    pub(super) fn flush_container_changes(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
    ) -> io::Result<()> {
        let mut containers = Vec::new();
        let mut shapes = Vec::new();
        let mut lids = Vec::new();
        let mut songs = Vec::new();
        let mut compost = Vec::new();
        let mut shelves = Vec::new();
        chunks.visit_pending(|loaded| {
            if (!loaded.circuit.containers.is_empty()
                || !loaded.circuit.shapes.is_empty()
                || !loaded.circuit.songs.is_empty()
                || !loaded.circuit.compost.is_empty()
                || !loaded.circuit.shelves.is_empty()
                || !loaded.circuit.lids.is_empty())
                && loaded.editable
                && self.allows_chunk(loaded)
                && loaded.writing.strong_count() == 0
            {
                containers.append(&mut loaded.circuit.containers);
                lids.append(&mut loaded.circuit.lids);
                songs.append(&mut loaded.circuit.songs);
                compost.append(&mut loaded.circuit.compost);
                shelves.append(&mut loaded.circuit.shelves);
                shapes.append(&mut loaded.circuit.shapes);
            }
        });
        // A hopper may hold the ground publication guard while committing
        // the new slot. Deliver callbacks here, outside that transaction.
        if !songs.is_empty()
            && let (Some(mobs), Some(live)) = (self.mobs.upgrade(), self.owner.upgrade())
            && let Some(sim) = mobs.get()
        {
            for (pos, playback) in songs {
                playback.publish(sim, chunks, &live, Some(self), pos);
                if !matches!(playback, jukebox::Playback::Silent) {
                    self.apply(chunks, ground, &[Action::SongChanged(pos)], None)?;
                }
            }
        }
        for pos in shelves {
            self.game_event(
                chunks,
                pos.map(|i| f64::from(i) + 0.5),
                "minecraft:block_activate",
                None,
            );
        }
        for pos in compost {
            self.notify(chunks, ground, pos, None)?;
            self.game_event(
                chunks,
                pos.map(|i| f64::from(i) + 0.5),
                "minecraft:block_change",
                None,
            );
        }
        if !lids.is_empty() {
            // Paper treats BlockRedstoneEvent here as a notification. Only
            // live menu leases determine the resulting power.
            let snapshot = Batch::default();
            for event in lids {
                match event {
                    openers::LidChange::Trapped(pos, old, new) => {
                        if old != new {
                            self.dispatch(chunks, &snapshot, pos, old, new);
                        }
                        self.apply(chunks, ground, &[Action::TrappedChest(pos)], None)?;
                    }
                    openers::LidChange::Open(pos, actor) => {
                        self.lid_event(chunks, pos, "minecraft:container_open", actor);
                    }
                    openers::LidChange::Close(pos, actor) => {
                        self.lid_event(chunks, pos, "minecraft:container_close", actor);
                    }
                }
            }
        }
        if !containers.is_empty() || !shapes.is_empty() {
            containers.sort_unstable();
            shapes.sort_unstable_by_key(|shape| shape.positions()[0]);
            let actions: Vec<_> = containers
                .into_iter()
                .map(Action::Analog)
                .chain(
                    shapes
                        .iter()
                        .flat_map(Shape::positions)
                        .copied()
                        .map(Action::Shape),
                )
                .collect();
            self.apply(chunks, ground, &actions, None)?;
        }
        Ok(())
    }

    pub(super) fn tick(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        index: &mut TickIndex,
        farming: Option<farming::Scheduled<'_>>,
    ) -> io::Result<()> {
        let mut keys = Vec::new();
        let mut activations = Vec::new();
        let mut deferred = Vec::new();
        let mut fresh = HashSet::new();
        let mut resume = Vec::new();
        let clocks = chunks.clocks();
        for &key in clocks.iter().chain(&chunks.dormant_keys()) {
            let visible = chunks.contains_key(&key);
            let loaded = chunks.clock(key);
            if !loaded.editable || !self.allows_chunk(loaded) {
                continue;
            }
            // A write token protects the published NBT, not the holder's
            // first activation. Registration itself never mutates that NBT.
            // BaseChunkSystemHooks.onChunkTicking runs post-processing
            // before unpacking either saved tick list.
            let state = if loaded.circuit.active == Some(false)
                || loaded.liquid.as_ref().is_some_and(|q| q.awaiting_posts)
            {
                None
            } else {
                live.tick_readiness(key)
            };
            if !loaded.circuit.unpacked
                && let Some(state) = state
                && state.tick_activation != 0
            {
                activations.push((state.tick_activation, key));
            }
            if !visible || loaded.writing.strong_count() != 0 {
                continue;
            }
            if !loaded.circuit.observed {
                fresh.insert(key);
                if !self.in_place_java || self.mobs.upgrade().is_some_and(|m| m.get().is_some()) {
                    pistons::restore(loaded, &self.registry);
                    loaded.circuit.plates = plates::count(&loaded.chunk.read().unwrap());
                }
                loaded.circuit.observed = true;
            }
            deferred.append(&mut loaded.circuit.deferred);
            resume.append(&mut loaded.circuit.resume);
            if loaded.circuit.active == Some(false) {
                // No scheduled container advances the clock. A recent
                // extinguish still expires on region time outside tick range.
                if !loaded.circuit.torches.is_empty() {
                    loaded.circuit.advance_clock();
                }
            } else if state.is_some_and(|state| {
                matches!(
                    state.status,
                    FullChunkStatus::EntityTicking | FullChunkStatus::BlockTicking
                )
            }) {
                keys.push(key);
            }
        }
        self.activate_blocks(chunks, activations)?;
        if let Some(farm) = &farming {
            farm.sim.tick_shriekers(chunks, live, &keys)?;
        }
        // Attaching a whole view does not create a neighbor change. Only
        // reconcile the seam where a previously tracked chunk gains a
        // missing input. In particular a lamp vetoed before save must not
        // schedule itself off merely because the world reopened.
        let mut seams = HashMap::<ChunkPos, Vec<(i32, i32)>>::new();
        for &key in &fresh {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let other = ChunkPos::new(key.x + dx, key.z + dz);
                    if !fresh.contains(&other)
                        && chunks
                            .get(&other)
                            .is_some_and(|l| l.editable && l.circuit.observed)
                    {
                        seams.entry(other).or_default().push((-dx, -dz));
                        seams.entry(key).or_default().push((dx, dz));
                    }
                }
            }
        }
        for (pos, edges) in seams {
            chunks[&pos].circuit_positions(pos, &edges, &mut deferred);
        }
        deferred.sort_unstable();
        deferred.dedup();
        self.run_indexed(chunks, ground, keys, deferred, index, farming)?;
        for action in resume {
            self.apply(chunks, ground, &[action], None)?;
        }
        Ok(())
    }

    fn torch_tick(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        pos: Pos,
        id: u32,
    ) -> io::Result<()> {
        let state = self.registry.block_state(id).unwrap();
        let key = chunk(pos);
        let Some(input) = torch::input(
            &self.signals(&|p| self.read(chunks, p), &self.preview(chunks)),
            pos,
            state,
        ) else {
            return Ok(());
        };
        let now = chunks[&key].circuit.now;
        let mut history = std::mem::take(&mut chunks.get_mut(&key).unwrap().circuit.torches);
        let decision = history.tick(pos, now, state, input, |on| {
            let next = if on { 15 } else { 0 };
            self.dispatch(chunks, &Batch::default(), pos, 15 - next, next) == i32::from(next)
        });
        let loaded = chunks.get_mut(&key).unwrap();
        loaded.circuit.torches = history;
        if let Some(lit) = decision.change {
            let next = crate::redstone::with_light(&self.registry, state, lit);
            self.write(loaded, pos, next)?;
            self.notify(chunks, ground, pos, Some(id))?;
        }
        let loaded = chunks.get_mut(&key).unwrap();
        if decision.burnout {
            loaded.effects.level_event(pos, torch::BURNOUT_EVENT);
        }
        if decision.delay > 0 {
            loaded.schedule(pos, &state.name, decision.delay, 0, self)?;
        }
        Ok(())
    }

    #[cfg(test)]
    fn run_active(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        keys: Vec<ChunkPos>,
        deferred: Vec<Pos>,
    ) -> io::Result<()> {
        self.run_indexed(
            chunks,
            ground,
            keys,
            deferred,
            &mut TickIndex::default(),
            None,
        )
    }

    fn run_indexed(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        keys: Vec<ChunkPos>,
        deferred: Vec<Pos>,
        index: &mut TickIndex,
        farming: Option<farming::Scheduled<'_>>,
    ) -> io::Result<()> {
        // Collect all due blocks before applying any. A lamp scheduled
        // by a button release must keep its full four ticks of delay.
        let due = index.collect(chunks, self, keys, self.environment.max_block_ticks)?;
        for tick in &due {
            if let Some(ty) = pending(&tick.name) {
                chunks
                    .get_mut(&chunk(tick.pos))
                    .unwrap()
                    .circuit
                    .due
                    .insert((tick.pos, ty));
            }
        }
        if !deferred.is_empty() {
            let actions = deferred
                .into_iter()
                .map(Action::Recheck)
                .collect::<Vec<_>>();
            self.apply(chunks, ground, &actions, None)?;
        }
        // ServerLevel.tickBlock reads the state at dispatch. Commit a run of
        // fire and plant updates before the next redstone listener observes
        // the world, and finish all block callbacks before the fluid pass.
        let plant_or_fire = |tick: &ticks::Tick| {
            tick.name == "minecraft:fire" || farming::scheduled_plant(&tick.name)
        };
        for run in due.chunk_by(|a, b| plant_or_fire(a) == plant_or_fire(b)) {
            if plant_or_fire(&run[0]) {
                if let Some(farming) = &farming {
                    farming.run(
                        chunks,
                        ground,
                        self,
                        run.iter().map(|t| (t.pos, t.name.as_str())),
                    )?;
                }
            } else {
                self.run_circuits(chunks, ground, run)?;
                if let Some(farm) = &farming {
                    // A falling observer updates the leaf it faces. Record
                    // that request before a later leaf can pulse it again.
                    farming::flush_scheduled(chunks, self, farm.sim, ground, farm.flow)?;
                }
            }
        }
        self.scan_commands(chunks)
    }

    fn run_circuits(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        ticks: &[ticks::Tick],
    ) -> io::Result<()> {
        for tick in ticks {
            let pos = tick.pos;
            if let Some(ty) = pending(&tick.name) {
                chunks
                    .get_mut(&chunk(pos))
                    .unwrap()
                    .circuit
                    .due
                    .remove(&(pos, ty));
            }
            let Some(id) = self.read(chunks, pos) else {
                continue;
            };
            let state = self.registry.block_state(id).unwrap();
            if state.name != tick.name {
                continue;
            }
            if command_block::named(&state.name) {
                self.command_tick(chunks, pos, &state.name)?;
                continue;
            }
            if state.name == "minecraft:sculk_shrieker" {
                if let Some(sim) = self.mobs.upgrade()
                    && let Some(sim) = sim.get()
                    && let Some(live) = self.owner.upgrade()
                {
                    sim.finish_shriek(chunks, &live, pos)?;
                }
                continue;
            }
            if kind(&state.name) == Kind::Sensor || state.name == "minecraft:sculk_catalyst" {
                self.sculk_tick(chunks, ground, pos, id)?;
                continue;
            }
            // A held wooden button rechecks its thinner pressed outline.
            // It stays powered without a second event, sound or edge.
            if let Kind::Button(delay @ 30) = kind(&state.name)
                && crate::redstone::powered(state)
                && self.allows_chunk(&chunks[&chunk(pos)])
                && let Some(sim) = self.mobs.upgrade()
                && let Some(sim) = sim.get()
                && sim.button_arrow(chunks, pos, id).is_some()
            {
                chunks
                    .get_mut(&chunk(pos))
                    .unwrap()
                    .schedule(pos, &tick.name, delay, 0, self)?;
                continue;
            }
            if kind(&state.name) == Kind::Tripwire {
                if crate::redstone::powered(state)
                    && self.allows_chunk(&chunks[&chunk(pos)])
                    && let Some(sim) = self.mobs.upgrade()
                    && let Some(sim) = sim.get()
                {
                    self.tripwire_tick(chunks, ground, sim, pos)?;
                }
            } else if state.name == crate::redstone::rail::DETECTOR {
                if crate::redstone::powered(state)
                    && self.allows_chunk(&chunks[&chunk(pos)])
                    && let Some(sim) = self.mobs.upgrade()
                    && let Some(sim) = sim.get()
                {
                    self.apply(
                        chunks,
                        ground,
                        &[Action::Detector(pos, sim.rail_cart(pos))],
                        None,
                    )?;
                }
            } else if let Kind::Plate(plate) = kind(&state.name) {
                if plate.current(state) > 0
                    && self.allows_chunk(&chunks[&chunk(pos)])
                    && let Some(sim) = self.mobs.upgrade()
                    && let Some(sim) = sim.get()
                {
                    self.plate_tick(chunks, ground, sim, pos, plate)?;
                }
            } else if matches!(kind(&state.name), Kind::Dispenser | Kind::Crafter) {
                let Some(live) = self.owner.upgrade() else {
                    continue;
                };
                let cooking = self.cooking.upgrade();
                let brewing = self.brewing.upgrade();
                let mobs = self.mobs.upgrade();
                let sim = mobs.as_ref().and_then(|m| m.get());
                let transfer = hoppers::Context {
                    registry: &self.registry,
                    barrel_rows: self.barrel_rows,
                    furnaces: cooking
                        .as_ref()
                        .and_then(|s| s.get())
                        .map(|s| s.tables.as_ref()),
                    brewing: brewing
                        .as_ref()
                        .and_then(|s| s.get())
                        .map(|s| s.tables.as_ref()),
                    events: sim.and_then(|s| Some((s.inventory_move_events.as_ref()?, &s.owner))),
                    pickup_events: None,
                };
                let complete = if state.name == crate::chunk::CRAFTER {
                    transfer.craft(
                        chunks,
                        &live,
                        ground,
                        &self.dirty,
                        sim,
                        pos,
                        state,
                        self.recipes.as_deref(),
                        self.maps.as_deref(),
                    )?
                } else {
                    let liquid = self.liquid.upgrade();
                    transfer.dispense(
                        chunks,
                        &live,
                        ground,
                        &self.dirty,
                        &self.treasure,
                        sim.map(|sim| farming::Scheduled {
                            sim,
                            flow: liquid.as_ref().and_then(|s| s.get()),
                        }),
                        self,
                        pos,
                        state,
                    )?
                };
                if !complete {
                    // Do not drop a pulse because a destination is temporarily
                    // pinned for a write or a checkpoint straddles the owner.
                    chunks
                        .get_mut(&chunk(pos))
                        .unwrap()
                        .schedule(pos, &state.name, 1, 0, self)?;
                }
            } else if kind(&state.name) == Kind::Torch {
                self.torch_tick(chunks, ground, pos, id)?;
            } else {
                self.apply(chunks, ground, &[Action::Tick(pos)], None)?;
            }
        }
        Ok(())
    }
}

impl Loaded {
    // Delivery waits until the owner sees the committed snapshot of
    // both halves of a double chest, even across a chunk boundary. Only
    // the live circuit pass marks a copied column as observed.
    pub(super) fn container_changed(&mut self, pos: Pos) {
        if (!self.copied || self.circuit.observed) && !self.circuit.containers.contains(&pos) {
            self.circuit.containers.push(pos);
        }
    }

    pub(super) fn container_shape_changed(&mut self, pos: Pos) {
        if (!self.copied || self.circuit.observed)
            && !self.circuit.shapes.contains(&Shape::Single(pos))
        {
            self.circuit.shapes.push(Shape::Single(pos));
        }
    }

    pub(super) fn captured_shapes(&mut self, positions: Vec<Pos>) {
        match positions.as_slice() {
            [] => {}
            [pos] => self.container_shape_changed(*pos),
            _ if !self.copied || self.circuit.observed => self
                .circuit
                .shapes
                .push(Shape::Capture(positions.into_boxed_slice())),
            _ => {}
        }
    }

    fn circuit_positions(&self, key: ChunkPos, edges: &[(i32, i32)], positions: &mut Vec<Pos>) {
        let snapshot = self.chunk.read().unwrap();
        for section in snapshot.sections() {
            let Some(palette) = section.block_palette() else {
                continue;
            };
            let active = |state: &BlockState| {
                let name = state.name().to_string_lossy();
                fence::supports(&name)
                    || matches!(
                        kind(&name),
                        Kind::Wire
                            | Kind::Lamp
                            | Kind::Bulb
                            | Kind::Hopper
                            | Kind::WoodenShelf
                            | Kind::Dispenser
                            | Kind::Crafter
                            | Kind::Trapdoor
                            | Kind::Door
                            | Kind::Gate
                            | Kind::Bell
                            | Kind::Note
                            | Kind::Skull
                            | Kind::Lever
                            | Kind::Button(_)
                            | Kind::Plate(_)
                            | Kind::Rail
                            | Kind::Piston
                            | Kind::Head
                            | Kind::Tripwire
                            | Kind::Hook
                            | Kind::Torch
                            | Kind::Repeater
                            | Kind::Comparator
                    )
            };
            if !palette.iter().any(active) {
                continue;
            }
            let devices: Vec<_> = palette.iter().map(active).collect();
            for i in 0..4096 {
                let x = (i & 15) as i32;
                let z = ((i >> 4) & 15) as i32;
                let reaches = |v, d| match d {
                    -1 => v < 3,
                    1 => v >= 13,
                    _ => true,
                };
                if section.block_index(i).is_some_and(|id| devices[id])
                    && edges
                        .iter()
                        .any(|&(dx, dz)| reaches(x, dx) && reaches(z, dz))
                {
                    positions.push([
                        key.x * 16 + x,
                        i32::from(section.y()) * 16 + ((i >> 8) as i32),
                        key.z * 16 + z,
                    ]);
                }
            }
        }
    }
}
