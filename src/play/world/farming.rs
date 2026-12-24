//! Planting and growth share the region's live block states. Player edits
//! pass through the file stripe and placement hook. Tick edits are checkpointed
//! with the other simulated blocks and respect the editability of imported columns.
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::drops::GroundItem;
use crate::player_data::Item;
use crate::redstone::offset;
use std::collections::HashSet;

mod actions;
mod aquatic;
pub(super) use aquatic::Rules as AquaticRules;
pub(in crate::play) use aquatic::coral::sound as coral_sound;
mod bamboo;
mod berries;
pub(in crate::play) mod blast;
pub(in crate::play) mod cake;
mod captured;
mod catalyst;
mod chorus;
pub(super) use catalyst::{Catalysts, tick_catalysts};
#[cfg(test)]
pub(super) mod comparisons;
mod copper;
pub(in crate::play) use copper::CopperUse;
pub(super) mod crops;
mod garden;
pub(super) use garden::Rules as GardenRules;
pub(in crate::play) use garden::sound as garden_sound;
pub(super) use garden::{pale_log, spread_resin};
pub(super) use garden::{partner as plant_partner, seed_drops};
mod destination;
pub(super) mod dispense;
pub(in crate::play) use dispense::Wear;
mod dragon_walls;
pub(super) use dragon_walls::DragonWalls;
pub(super) mod wither;
pub(super) use wither::WitherBlocks;
mod dried_ghast;
pub(in crate::play) use dried_ghast::ID as DRIED_GHAST;
mod amethyst;
pub(super) mod dripleaf;
mod dripstone;
pub(in crate::play) use dripstone::clay_lift;
mod effects;
mod eyeblossom;
pub(super) use effects::particle;
mod eyes;
mod fire;
mod lightning;
pub(in crate::play) use fire::Ignition;
pub(super) use fire::lava_barriers;
pub(super) use lightning::lightning;
mod frost;
pub(super) mod golem;
mod grass;
pub(in crate::play) mod gravity;
mod hive;
mod index;
mod leaf_ticks;
mod leaves;
mod nether;
pub(super) use leaves::ravager_leaves;
pub(in crate::play) mod bubble;
pub(super) mod frogspawn;
pub(in crate::play) mod lily;
mod plant;
mod portal;
pub(super) mod raid_door;
pub(in crate::play) mod turtle;
pub(in crate::play) use plant::can_replace_block;
pub(super) use plant::{can_replace_id, enderman_placement};
pub(in crate::play) mod pointed;
pub(super) mod precipitation;
mod saplings;
pub(super) use saplings::Rules as TreeRules;
#[cfg(test)]
mod sign_tests;
mod snow;
#[cfg(test)]
mod snow_comparison;
mod soil;
pub(in crate::play) use soil::dirt_lift;
pub(super) use soil::solid as legacy_solid;
mod splash;
pub(super) use splash::{douse_candle, douse_water};
pub(in crate::play) mod attached;
mod ore;
mod stems;
mod thaw;
pub(in crate::play) mod trample;
#[cfg(test)]
mod vegetation_comparison;
mod vines;
pub(in crate::play) use ore::{is_ore as redstone_ore, lighten as light_ore};
pub(in crate::play) mod scaffold;
pub(in crate::play) mod sniffer;
mod sponge;
pub(super) use index::FastRandom;
pub(super) fn flush_scheduled(
    chunks: &mut Chunks,
    power: &circuit::Simulation,
    sim: &mobs::Simulation,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
) -> io::Result<()> {
    loop {
        let checks = fire::schedule::flush(chunks, power)?;
        let immediate = leaf_ticks::flush_leaves(chunks, power)?;
        if immediate.is_empty() && checks.is_empty() {
            return Ok(());
        }
        // Snapshot only after scheduled requests enter the chunks, so the
        // immediate shape edits cannot overwrite newly saved ticks.
        let mut patch = Patch::new(sim, chunks, ground);
        let mut delayed = Vec::new();
        thaw::recheck(&mut patch, checks)?;
        for pos in immediate {
            let Some(state) = patch.block(pos) else {
                continue;
            };
            if *state.name() == portal::ID {
                portal::collapse(&mut patch, pos)?;
            } else if garden::replaceable_pair(&state) && garden::orphan(&patch, pos, &state) {
                patch.set(pos, garden::empty(&state))?;
            } else if *state.name() == pointed::ID {
                pointed::refresh(&mut patch, pos, &state)?;
            } else if crate::chunk::Campfire::block(&state) {
                // CampfireBlock.updateShape only checks the block directly below.
                if let Some(below) = patch.block(offset(pos, 0))
                    && let Some(state) = state.expanded_state(patch.registry)
                {
                    let signal = if *below.name() == "minecraft:hay_block" {
                        "true"
                    } else {
                        "false"
                    };
                    patch.set(pos, state.with_property("signal_fire", signal))?;
                }
            } else if *state.name() == frogspawn::ID {
                frogspawn::support(&mut patch, pos)?;
            } else if *state.name() == lily::ID {
                lily::support(&mut patch, pos)?;
            } else if gravity::powder(&state) {
                gravity::refresh(&mut patch, pos, state)?;
            } else if *state.name() == garden::CARPET {
                garden::reshape(&mut patch, pos, &state)?;
            } else if bamboo::is_bamboo(&state) {
                bamboo::support::propagate(&mut patch, offset(pos, 1))?;
            } else if sponge::is_sponge(&state) {
                sponge::update(&mut patch, pos, &state)?;
            } else if let Some(vine) = vines::kind(&state) {
                if let Some(name) = vine.update(&mut patch, pos, &state)? {
                    delayed.push((pos, name.to_owned(), 1));
                }
            } else if *state.name() == garden::hanging::ID {
                garden::hanging::update(&mut patch, pos, &state)?;
            } else if *state.name() == dripleaf::BIG || *state.name() == dripleaf::STEM {
                dripleaf::refresh(&mut patch, chunks, power, pos, &state, false)?;
            } else if chorus::is_chorus(&state) && chorus::update(&mut patch, pos, &state)? {
                delayed.push((pos, state.name().to_string_lossy(), 1));
            } else if aquatic::coral::living(&state) && aquatic::coral::dry(&patch, pos, &state) {
                use crate::random::RandomSource;
                let delay =
                    precipitation::with_level_random(|r| Ok(60 + r.next_bounded(40) as u8))?;
                delayed.push((pos, state.name().to_string_lossy(), delay));
            }
        }
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, Some(power))?;
        for (pos, name, delay) in delayed {
            if let Some(loaded) = chunks.get_mut(&cell(pos)) {
                loaded.schedule(pos, &name, delay, 0, power)?;
            }
        }
    }
}

pub(in crate::play) fn leaf_name(name: &str) -> bool {
    leaves::leaf_name(name)
}

pub(in crate::play) fn scheduled_plant(name: &str) -> bool {
    name == thaw::ICE
        || matches!(name, bubble::WATER | bubble::COLUMN)
        || name == crate::hopper::compost::ID
        || name == bamboo::STALK
        || matches!(name, chorus::FLOWER | chorus::PLANT)
        || vines::scheduled(name)
        || aquatic::coral::scheduled(name)
        || eyeblossom::scheduled(name)
        || dripleaf::member(name)
        || name == garden::hanging::ID
        || name == pointed::ID
        || name == crate::chunk::heart::ID
        || name == DRIED_GHAST
        || name == frogspawn::ID
        || gravity::IDS.contains(&name)
        || name == scaffold::ID
        || dripstone::scheduled(name)
        || leaf_name(name)
}

pub(in crate::play) fn sapling_name(name: &str) -> bool {
    saplings::is_sapling(name)
}

type Pos = [i32; 3];

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

#[derive(Default)]
pub(super) struct Local {
    index: index::Index,
    leaves: leaf_ticks::Updates,
    timers: fire::schedule::Updates,
    fire_vetoes: HashMap<Pos, fire::Neighborhood>,
    schedule_blocks: bool,
    ticking: bool,
    changed: Vec<Pos>,
    pending: HashSet<Pos>,
}

impl Local {
    pub(super) fn has_updates(&self) -> bool {
        self.leaves.pending() || self.timers.pending()
    }

    pub(super) fn new(schedule_blocks: bool) -> Self {
        Self {
            schedule_blocks,
            ..Self::default()
        }
    }

    fn changed(&mut self, pos: Pos) {
        // A peripheral chunk may see the same edit many times while it is
        // outside block-ticking range. Keep only the first place in line.
        if self.pending.insert(pos) {
            self.changed.push(pos);
        }
    }

    pub(super) fn notify(&mut self, pos: Pos, old: &BlockState, new: &BlockState) {
        if self.schedule_blocks {
            self.leaves.notify(pos, new);
            self.timers.notify(pos, old, new);
        }
        // Neither growth nor hydration by itself changes the supporting
        // material. New plants and conversions require a shape check.
        if old.name() != new.name()
            || (old.property("age") == new.property("age")
                && old.property("moisture") == new.property("moisture"))
        {
            self.changed(pos);
        }
    }

    // A final edit can be saved before its neighbor callback runs. Rebuild
    // checks for live plants on activation, including mature crops that no
    // longer random tick. Skip sections without relevant palette entries.
    fn activate(data: &ChunkData, support: &mut Vec<Pos>) {
        let _trace = crate::scheduler::trace::span("activate");
        let key = data.pos();
        for section in data.sections() {
            let Some(palette) = section.block_palette() else {
                continue;
            };
            let Some(first) = palette.iter().position(plant::needs_support) else {
                continue;
            };
            let mut relevant = vec![false; first];
            relevant.push(true);
            relevant.extend(palette[first + 1..].iter().map(plant::needs_support));
            index::scan(section, &relevant, |i, _| {
                let n = i as i32;
                support.push([
                    (key.x << 4) | (n & 15),
                    (i32::from(section.y()) << 4) | (n >> 8),
                    (key.z << 4) | ((n >> 4) & 15),
                ]);
            });
        }
    }
}

struct Edit {
    pos: Pos,
    old: BlockState,
    new: BlockState,
    revision: u64,
    // A fire callback can draw its placement delay before its next spread
    // attempt. Preserve that request's order through staged publication.
    fire_delay: Option<(u64, u8)>,
    // FrostedIceBlock.tick already handled onPlace and neighborChanged
    // against its live overlay. Publication must not repeat either.
    thawed: bool,
}

#[derive(Default)]
struct Batch {
    falling: Vec<mobs::Falling>,
    tnt: Vec<mobs::tnt::Primed>,
    dispensed: Option<dispense::Actor>,
    primed: Vec<Pos>,
    block_spawns: Vec<crate::mobs::Mob>,
    burnt_hives: Vec<(Pos, BlockState, crate::chunk::Hive)>,
    portal_removals: Vec<(Pos, blast::containers::Effect)>,
    portal_ignition: Option<Pos>,
    portal_known_shape: Vec<usize>,
    nests: Vec<Pos>,
    harvest: Option<hive::Harvest>,
    restored_shapes: Vec<Pos>,
    fire_vetoes: HashMap<Pos, fire::Neighborhood>,
    updated: HashMap<ChunkPos, Arc<ChunkData>>,
    edits: Vec<Edit>,
    // Indices requiring full block callbacks, including a powered rod's
    // release tick when the weathering stage changes its block type.
    notify_neighbors: Vec<usize>,
    items: Vec<GroundItem>,
    experience: Vec<([f64; 3], i32, crate::experience::OrbOrigin)>,
    events: Vec<(Pos, i32, u32)>,
    vibrations: Vec<(Pos, &'static str, Option<i32>)>,
    shearing: Vec<(Pos, Option<i32>)>,
    blooms: Vec<eyeblossom::Bloom>,
    tilt: Vec<dripleaf::Effect>,
    plant_ticks: Vec<(Pos, &'static str, i32)>,
    happy: Vec<Pos>,
    snow_lifts: Vec<(Pos, u8)>,
    dirt_lifts: Vec<Pos>,
    farmland_changes: Vec<(Pos, Option<crate::play::PlateEntity>)>,
    clay_drips: Vec<(Pos, Pos)>,
    deferred_ice: Vec<Pos>,
}

impl Batch {
    fn publish(
        self,
        sim: &mobs::Simulation,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        scheduled: Option<&circuit::Simulation>,
    ) -> io::Result<()> {
        // EndPlatformFeature destroys blocks before installing their
        // replacements. Fresh orbs resolve collisions against that terrain.
        // A failed award must not leave already-saved blocks unpublished.
        let award = if self.experience.is_empty() {
            Ok(())
        } else {
            ground.award_many(chunks, &self.experience)
        };
        for (key, data) in self.updated {
            let loaded = chunks.get_mut(&key).expect("owner retained farm chunk");
            loaded.replace(data);
            sim.dirty.mark(key, loaded);
        }
        sim.publish_falls(self.falling);
        sim.publish_tnt(self.tnt);
        if let Some(actor) = self.dispensed {
            actor.publish(sim, chunks)?;
        }
        for pos in self.primed {
            sim.tnt_sound(chunks, pos, None);
        }
        sim.publish_block_spawns(self.block_spawns);
        if let Some(pos) = self.portal_ignition {
            return fire::portal::publish(chunks, pos, &self.edits);
        }
        for pos in self.deferred_ice {
            chunks
                .get_mut(&cell(pos))
                .unwrap()
                .farm
                .timers
                .defer_ice(pos);
        }
        // Keep captured update flags even when a listener interleaves rim,
        // interior and added snapshots. Publish each run in list order.
        let mut known_shape = self.portal_known_shape.iter().copied().peekable();
        let mut publication = watchers::Publication::new(self.edits.len());
        let mut publishing_known_shape = false;
        let circuit = (!self.notify_neighbors.is_empty()
            || !self.plant_ticks.is_empty()
            || !self.tilt.is_empty()
            || !self.vibrations.is_empty()
            || !self.shearing.is_empty()
            || !self.farmland_changes.is_empty())
        .then(|| sim.circuit.upgrade())
        .flatten();
        let receiver = scheduled.or_else(|| circuit.as_ref().and_then(|c| c.get()));
        for (i, edit) in self.edits.iter().enumerate() {
            let known = known_shape.next_if_eq(&i).is_some();
            if known != publishing_known_shape {
                publication.finish();
                let remaining = self.edits.len() - i;
                publication = if known {
                    watchers::Publication::known_shape(remaining)
                } else {
                    watchers::Publication::new(remaining)
                };
                publishing_known_shape = known;
            }
            let loaded = chunks.get_mut(&cell(edit.pos)).unwrap();
            if known {
                loaded.farm.leaves.known_portal();
                publication.push(loaded, edit.pos, &edit.old, &edit.new, false, edit.revision);
                continue;
            }
            if !loaded.lids.is_empty()
                && edit.old.name() != edit.new.name()
                && crate::chunk::ChestPair::material(&edit.old)
                    .is_some_and(crate::chunk::ChestPair::copper)
            {
                // A wax or oxidation change replaces the lid block ID and
                // its hinge sound. Retire the old viewer before re-opening.
                loaded.reshape_lid(edit.pos);
            }
            loaded.farm.timers.prepared(edit.fire_delay, edit.thawed);
            publication.push(loaded, edit.pos, &edit.old, &edit.new, false, edit.revision);
            if scheduled.is_none()
                && !self.restored_shapes.contains(&edit.pos)
                && !(receiver.is_some() && self.notify_neighbors.binary_search(&i).is_ok())
            {
                loaded.container_shape_changed(edit.pos);
            }
            if crate::fluids::containers::is_cauldron(&edit.new)
                || *edit.new.name() == "minecraft:end_portal_frame"
            {
                loaded.container_changed(edit.pos);
            }
        }
        publication.finish();
        // A reset can wake nearby observers without a write or revision.
        // Publish the ordered capture once, anchored in its first column.
        if let Some(&pos) = self.restored_shapes.first() {
            chunks
                .get_mut(&cell(pos))
                .unwrap()
                .captured_shapes(self.restored_shapes);
        }
        for (pos, states) in self.fire_vetoes {
            let loaded = chunks.get_mut(&cell(pos)).unwrap();
            loaded.farm.fire_vetoes.insert(pos, states);
        }
        for (pos, layers) in self.snow_lifts {
            sim.players.raise_snow(pos, layers);
        }
        for pos in self.dirt_lifts {
            if chunks[&cell(pos)]
                .chunk
                .read()
                .unwrap()
                .block(pos[0], pos[1], pos[2])
                .is_some_and(|state| *state.name() == "minecraft:dirt")
            {
                sim.push_entities_up(
                    ground,
                    pos,
                    |key| {
                        chunks
                            .get(&key)
                            .is_some_and(|c| c.editable && (!c.copied || ground.in_place_java))
                    },
                    |body| dirt_lift(pos, body),
                );
                sim.players.raise_dirt(pos);
            }
        }
        for (mud, tip) in self.clay_drips {
            sim.push_entities_up(
                ground,
                mud,
                |key| {
                    chunks
                        .get(&key)
                        .is_some_and(|c| c.editable && (!c.copied || ground.in_place_java))
                },
                |body| clay_lift(mud, body),
            );
            sim.players.raise_clay(mud);
            if let Some(power) = receiver {
                power.game_event(
                    chunks,
                    mud.map(|axis| f64::from(axis) + 0.5),
                    "minecraft:block_change",
                    None,
                );
            }
            effects::level(&sim.players, tip, 1504, 0);
        }
        if !self.items.is_empty() {
            ground.publish(self.items);
        }
        for (pos, event, data) in self.events {
            effects::level(&sim.players, pos, event, data);
        }
        for bloom in self.blooms {
            bloom.send(sim, chunks);
        }
        if let Some(power) = receiver {
            for (pos, event, player) in self.vibrations {
                power.game_event(chunks, pos.map(|axis| f64::from(axis) + 0.5), event, player);
            }
            for (pos, actor) in self.farmland_changes {
                power.contact_event(chunks, sim, pos, "minecraft:block_change", actor.as_ref());
            }
            for (pos, player) in self.shearing {
                power.game_event(
                    chunks,
                    pos.map(|axis| f64::from(axis) + 0.5),
                    "minecraft:shear",
                    player,
                );
            }
            for effect in self.tilt {
                effect.publish(chunks, sim, power)?;
            }
            for (pos @ [x, y, z], name, delay) in self.plant_ticks {
                let Some(loaded) = chunks.get_mut(&cell(pos)) else {
                    continue;
                };
                let current = loaded
                    .chunk
                    .read()
                    .unwrap()
                    .block(x, y, z)
                    .is_some_and(|s| *s.name() == name);
                if current {
                    loaded.schedule_block(pos, name, delay, 0, power)?;
                }
            }
        }
        // An observer's falling edge can be next in this very dispatch.
        // It must see its input while still powered, exactly once.
        if self.notify_neighbors.is_empty() {
            if let Some(power) = scheduled {
                power.scheduled_shapes(chunks, ground, self.edits.iter().map(|e| e.pos))?;
            }
        } else if let Some(power) = receiver {
            for (i, edit) in self.edits.iter().enumerate() {
                if self.notify_neighbors.binary_search(&i).is_ok() {
                    power.notify(chunks, ground, edit.pos, sim.registry.block_id(&edit.old))?;
                } else if scheduled.is_some() {
                    power.scheduled_shapes(chunks, ground, std::iter::once(edit.pos))?;
                }
            }
        }
        for (pos, old, hive) in self.burnt_hives {
            sim.broken_hive(chunks, pos, &old, hive, None, false)?;
        }
        if let Some(owner) = sim.owner.upgrade() {
            for (pos, effect) in self.portal_removals {
                effect.publish(sim, chunks, &owner, pos, None)?;
            }
        }
        if let Some(harvest) = self.harvest {
            harvest.release(sim, chunks);
        }
        // Natural decay, melting and plant support checks publish here
        // outside the scheduled block phase as well. Keep observer routing
        // separate so an ordinary random tick never replays captured shapes.
        for (index, edit) in self.edits.iter().enumerate() {
            let new = edit.new.name();
            if self.portal_known_shape.binary_search(&index).is_err()
                && edit.old.name() != new
                && (*new == "minecraft:air"
                    || *new == "minecraft:end_portal"
                    || *new == "minecraft:fire"
                    || *new == "minecraft:water")
                && let Some(old) = sim.registry.block_id(&edit.old)
                && let Some(circuit) = sim.circuit.upgrade()
                && let Some(power) = circuit.get()
            {
                power.support_loss(chunks, ground, edit.pos, old)?;
            }
        }
        if let Some(flow) = flow {
            for (index, edit) in self.edits.iter().enumerate() {
                if self.portal_known_shape.binary_search(&index).is_err()
                    && edit.old.name() != edit.new.name()
                {
                    flow.notify(chunks, ground, edit.pos)?;
                }
            }
        }
        award
    }
}

struct Patch<'a> {
    sim: &'a mobs::Simulation,
    ground: &'a ground::Ground,
    settings: crate::config::Farming,
    cactus_check_survival_before_growth: bool,
    registry: &'a RegistrySnapshot,
    terrain: HashMap<ChunkPos, Arc<ChunkData>>,
    tick_patch: bool,
    writing: HashSet<ChunkPos>,
    blocked_fruit: Vec<Pos>,
    fire_players: std::cell::OnceCell<(i32, Vec<[f64; 3]>)>,
    fertilizing: bool,
    pending_tree: Option<captured::Tree>,
    pending_bamboo: Vec<GrowthChange>,
    light: point_light::Light,
    drops: Vec<(ground::Source, Item)>,
    burnt_books: Vec<([f64; 3], Item)>,
    batch: Batch,
}

impl<'a> Patch<'a> {
    fn new(sim: &'a mobs::Simulation, chunks: &Chunks, ground: &'a ground::Ground) -> Self {
        Self::snapshot(sim, chunks, ground, false)
    }

    fn for_tick(sim: &'a mobs::Simulation, chunks: &Chunks, ground: &'a ground::Ground) -> Self {
        Self::snapshot(sim, chunks, ground, chunks.tick_lists.ready)
    }

    fn snapshot(
        sim: &'a mobs::Simulation,
        chunks: &Chunks,
        ground: &'a ground::Ground,
        tick_patch: bool,
    ) -> Self {
        let mut terrain = HashMap::new();
        let mut writing = HashSet::new();
        if tick_patch {
            terrain = chunks.take_terrain(TerrainKind::Gameplay, |_, loaded| {
                loaded.editable && (!loaded.copied || ground.in_place_java)
            });
            for &key in chunks.clocks().iter() {
                if chunks[&key].writing.strong_count() != 0 {
                    writing.insert(key);
                }
            }
        } else {
            for (&key, loaded) in chunks {
                if loaded.editable && (!loaded.copied || ground.in_place_java) {
                    terrain.insert(key, loaded.chunk.read().unwrap().clone());
                    if loaded.writing.strong_count() != 0 {
                        writing.insert(key);
                    }
                }
            }
        }
        let live = sim.reload.current();
        Self {
            sim,
            ground,
            settings: live.as_deref().map_or(&sim.farming, |s| &s.farming).clone(),
            cactus_check_survival_before_growth: live
                .as_deref()
                .map_or(sim.cactus_check_survival_before_growth, |s| {
                    s.cactus_check_survival_before_growth
                }),
            registry: &sim.registry,
            terrain,
            tick_patch,
            writing,
            blocked_fruit: Vec::new(),
            fire_players: Default::default(),
            fertilizing: false,
            pending_tree: None,
            pending_bamboo: Vec::new(),
            light: sim.owner_light(),
            drops: Vec::new(),
            burnt_books: Vec::new(),
            batch: Batch::default(),
        }
    }

    fn block(&self, pos @ [x, y, z]: Pos) -> Option<BlockState> {
        self.terrain.get(&cell(pos))?.block(x, y, z).cloned()
    }

    // LeavesDecayEvent has no proposed state. At these BlockFadeEvent
    // call sites CraftBukkit checks cancellation and uses the original
    // replacement even if a listener changed the event's snapshot.
    fn allow_decay(&self, pos: Pos, state: &BlockState, fade: Option<BlockState>) -> bool {
        if self.writing.contains(&cell(pos)) {
            return false;
        }
        let Some(handler) = &self.sim.decay_events else {
            return true;
        };
        let (Some(chunk), Some(owner)) = (self.terrain.get(&cell(pos)), self.sim.owner.upgrade())
        else {
            return false;
        };
        handler(DecayEvent {
            pos,
            old: state.clone(),
            fade,
            chunk: chunk.clone(),
            owner,
        })
    }

    fn set(&mut self, pos: Pos, new: BlockState) -> io::Result<bool> {
        self.set_inner(pos, new, false)
    }

    fn drains_block_entity(&self, old: &BlockState, new: &BlockState) -> bool {
        old.property("waterlogged").is_some_and(|v| *v == "true")
            && self
                .registry
                .chunk_metadata(old)
                .is_some_and(|m| m.has_block_entity)
            && self
                .registry
                .chunk_metadata(new)
                .is_some_and(|m| m.has_block_entity)
            && *new == old.clone().with_property("waterlogged", "false")
    }

    fn set_inner(
        &mut self,
        pos @ [x, y, z]: Pos,
        new: BlockState,
        entity: bool,
    ) -> io::Result<bool> {
        let key = cell(pos);
        if self.writing.contains(&key) || !self.sim.dimension.build_range().contains(&y) {
            return Ok(false);
        }
        let Some(data) = self.terrain.get(&key) else {
            return Ok(false);
        };
        let Some(current) = data.block(x, y, z) else {
            return Ok(false);
        };
        if current == &new {
            return Ok(false);
        }
        // Relighting, waterlogging and hay-bale updates change only a
        // campfire's palette state. Preserve its slots and cooking clocks.
        let campfire = !entity
            && current.name() == new.name()
            && crate::chunk::Campfire::block(current)
            && data.campfire(pos, self.registry).is_ok();
        let preserve_entity = campfire || (!entity && self.drains_block_entity(current, &new));
        if !preserve_entity
            && self
                .registry
                .chunk_metadata(current)
                .is_none_or(|m| m.has_block_entity)
        {
            return Ok(false);
        }
        if self.registry.chunk_metadata(&new).is_none_or(|m| {
            m.has_block_entity != (entity || preserve_entity)
                || (entity
                    && *new.name() != "minecraft:bee_nest"
                    && *new.name() != golem::wither::SKULL
                    && *new.name() != "minecraft:sculk_sensor"
                    && *new.name() != "minecraft:sculk_shrieker"
                    && *new.name() != "minecraft:end_portal"
                    && *new.name() != "minecraft:end_gateway")
        }) {
            return Err(invalid("invalid crop block state"));
        }
        let data = Arc::make_mut(self.terrain.get_mut(&key).unwrap());
        let old = data
            .set_block(x, y, z, new.clone())
            .map_err(io::Error::other)?;
        self.batch.edits.push(Edit {
            pos,
            old,
            new,
            revision: data.block_revision(),
            fire_delay: None,
            thawed: false,
        });
        Ok(true)
    }

    fn brightness(&mut self, pos: Pos) -> io::Result<u8> {
        let (sky, block) = self.light.sample(&self.terrain, self.registry, pos)?;
        Ok(sky.max(block))
    }

    fn local_brightness(&mut self, pos: Pos) -> io::Result<u8> {
        let (sky, block) = self.light.sample(&self.terrain, self.registry, pos)?;
        let (day, weather) = self.sim.clock.climate();
        let dark = crate::mobs::sky_darkening(day, weather.rain, weather.thunder);
        Ok(sky.saturating_sub(dark).max(block))
    }

    fn raining_at(&self, pos: Pos) -> bool {
        self.sim.raining_at(&self.terrain, pos)
    }

    fn solid(&self, state: &BlockState) -> Option<bool> {
        let id = self.registry.block_id(state)?;
        Some(
            self.sim
                .fluids
                .as_ref()
                .and_then(|f| f.solid(id))
                .unwrap_or_else(|| soil::solid(self.registry, state)),
        )
    }

    fn drop_item(&mut self, pos: Pos, item: Item, face: usize) {
        self.drops.push((ground::Source::Face(pos, face), item));
    }

    fn break_cactus(&mut self, pos: Pos, state: &BlockState) -> io::Result<()> {
        if let Some(id) = self.registry.block_id(state) {
            self.batch.events.push((pos, 2001, id));
        }
        self.drops
            .push((ground::Source::Block(pos), Item::new("cactus", 1)?));
        Ok(())
    }

    fn happy(&mut self, pos: Pos) {
        self.batch.happy.push(pos);
    }

    fn finish(mut self, chunks: &Chunks) -> io::Result<Batch> {
        saplings::populate(&mut self)?;
        for edit in &self.batch.edits {
            let key = cell(edit.pos);
            if let Some(data) = self.terrain.remove(&key) {
                self.batch.updated.insert(key, data);
            }
        }
        if self.tick_patch {
            // Only the random tick pass lends out this map. Never cache a
            // staged edit before its publication succeeds.
            for &key in self.batch.updated.keys() {
                self.terrain
                    .insert(key, chunks[&key].chunk.read().unwrap().clone());
            }
            chunks.return_terrain(TerrainKind::Gameplay, self.terrain);
        }
        if !self.drops.is_empty() && self.sim.clock.rules().block_drops {
            for (source, item) in self.drops {
                self.batch
                    .items
                    .extend(self.ground.prepare(chunks, source, vec![item])?);
            }
        }
        for (origin, book) in self.burnt_books {
            self.batch.items.extend(self.ground.prepare(
                chunks,
                ground::Source::Mob(origin),
                vec![book],
            )?);
        }
        Ok(self.batch)
    }

    fn check_support(&mut self, pos: Pos) -> io::Result<()> {
        let Some(state) = self.block(pos) else {
            return Ok(());
        };
        if *state.name() == "minecraft:fire" || *state.name() == "minecraft:soul_fire" {
            fire::update_shape(self, pos, &state)?;
        } else if *state.name() == "minecraft:farmland" || *state.name() == soil::DIRT_PATH {
            soil::survival(self, pos, &state)?;
        } else if plant::survives(self, pos, &state)? {
            if *state.name() == "minecraft:attached_melon_stem"
                || *state.name() == "minecraft:attached_pumpkin_stem"
            {
                stems::update_shape(self, pos, &state)?;
            }
        } else if cake::block(&state.name().to_string_lossy()) {
            cake::remove_unsupported(self, pos, &state)?;
        } else if garden::orphan(self, pos, &state) {
            self.set(pos, garden::empty(&state))?;
        } else {
            self.break_block(pos, &state)?;
        }
        Ok(())
    }

    /// Remove a block whose support is gone. Water takes its place when the
    /// block was waterlogged or grew underwater, and the loot table pays out.
    fn break_block(&mut self, pos: Pos, state: &BlockState) -> io::Result<()> {
        let replacement = if (aquatic::plant(&state.name().to_string_lossy())
            || state.property("waterlogged").is_some_and(|v| *v == "true"))
            && aquatic::full_water(self.registry, state)
        {
            BlockState::new("minecraft:water").with_property("level", "0")
        } else {
            BlockState::new("minecraft:air")
        };
        self.break_block_into(pos, state, replacement)
    }

    fn break_block_into(
        &mut self,
        pos: Pos,
        state: &BlockState,
        replacement: BlockState,
    ) -> io::Result<()> {
        if self.set(pos, replacement)? {
            if let Some(id) = self.registry.block_id(state) {
                self.batch.events.push((pos, 2001, id));
            }
            if let Some(tables) = &self.sim.loot {
                let mut random = reward_random()?;
                let items = seed_drops(state, None, &mut random)?
                    .or_else(|| tables.drops_with_random(self.registry, state, None, &mut random));
                self.drops.extend(
                    items
                        .into_iter()
                        .flatten()
                        .map(|item| (ground::Source::Block(pos), item)),
                );
            }
        }
        Ok(())
    }
}

pub(super) fn trample_soil(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    pos: Pos,
    state: &BlockState,
    actor: trample::Actor,
) -> io::Result<bool> {
    let source = match &actor {
        trample::Actor::Player(id, _) => crate::play::PlateEntity::Player(*id),
        trample::Actor::Mob(id, mob) => crate::play::PlateEntity::Mob(*id, mob.clone()),
    };
    let patch = Patch::new(sim, chunks, ground);
    if !patch.allow_trample(pos, state, actor) {
        return Ok(false);
    }
    // A physical or block-change listener can edit this column on its owner.
    let mut patch = Patch::new(sim, chunks, ground);
    if patch.block(pos).as_ref() != Some(state)
        || !soil::convert_farmland(&mut patch, pos, state, Some(source))?
    {
        return Ok(false);
    }
    patch
        .finish(chunks)?
        .publish(sim, chunks, ground, None, None)?;
    Ok(true)
}

pub(super) struct Scheduled<'a> {
    pub sim: &'a mobs::Simulation,
    pub flow: Option<&'a liquid::Simulation>,
}

impl Scheduled<'_> {
    // Share the terrain snapshot only until the next circuit callback.
    // An earlier fire may have replaced a later entry's target.
    pub(super) fn run<'a>(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        power: &circuit::Simulation,
        ticks: impl Iterator<Item = (Pos, &'a str)>,
    ) -> io::Result<()> {
        let mut patch = Patch::new(self.sim, chunks, ground);
        for (pos, expected) in ticks {
            if expected == crate::chunk::heart::ID {
                patch
                    .finish(chunks)?
                    .publish(self.sim, chunks, ground, self.flow, Some(power))?;
                self.sim.awaken_heart(chunks, pos)?;
                patch = Patch::new(self.sim, chunks, ground);
                continue;
            }
            if expected == DRIED_GHAST {
                patch
                    .finish(chunks)?
                    .publish(self.sim, chunks, ground, self.flow, Some(power))?;
                dried_ghast::tick(self.sim, chunks, ground, power, self.flow, pos)?;
                patch = Patch::new(self.sim, chunks, ground);
                continue;
            }
            if expected == frogspawn::ID {
                patch
                    .finish(chunks)?
                    .publish(self.sim, chunks, ground, self.flow, Some(power))?;
                frogspawn::tick(self.sim, chunks, ground, power, self.flow, pos)?;
                patch = Patch::new(self.sim, chunks, ground);
                continue;
            }
            if expected == crate::hopper::compost::ID {
                patch
                    .finish(chunks)?
                    .publish(self.sim, chunks, ground, self.flow, Some(power))?;
                super::composter::ready(self.sim, chunks, ground, power, pos)?;
                patch = Patch::new(self.sim, chunks, ground);
                continue;
            }
            if matches!(
                expected,
                crate::chunk::brush::SAND | crate::chunk::brush::GRAVEL
            ) {
                // BrushableBlock.tick also updates the block entity and
                // reschedules itself. Don't overwrite the new tick or loot
                // with a preceding leaf or sand snapshot from this batch.
                patch
                    .finish(chunks)?
                    .publish(self.sim, chunks, ground, self.flow, Some(power))?;
                super::archaeology::tick(
                    self.sim, chunks, ground, power, self.flow, pos, expected,
                )?;
                patch = Patch::new(self.sim, chunks, ground);
                continue;
            }
            if let Some(state) = patch.block(pos)
                && *state.name() == expected
            {
                if expected == "minecraft:fire" {
                    fire::tick(&mut patch, chunks, pos, &state)?;
                } else if expected == thaw::ICE {
                    thaw::tick(&mut patch, chunks, pos, &state)?;
                } else if matches!(expected, bubble::WATER | bubble::COLUMN) {
                    bubble::tick(&mut patch, pos, &state)?;
                } else if dripstone::scheduled(expected) {
                    dripstone::tick(&mut patch, pos, &state)?;
                } else if gravity::IDS.contains(&expected) {
                    gravity::tick(&mut patch, pos, &state)?;
                } else if expected == scaffold::ID {
                    scaffold::tick(&mut patch, pos, &state)?;
                } else if expected == pointed::ID {
                    pointed::tick(&mut patch, pos, &state)?;
                } else if expected == bamboo::STALK {
                    bamboo::support::tick(&mut patch, pos, &state)?;
                } else if chorus::is_chorus(&state) {
                    chorus::tick(&mut patch, pos, &state)?;
                } else if let Some(vine) = vines::kind(&state) {
                    vine.tick(&mut patch, pos, &state)?;
                } else if aquatic::coral::living(&state) {
                    aquatic::coral::tick(&mut patch, pos, &state)?;
                } else if expected == garden::hanging::ID {
                    patch.check_support(pos)?;
                } else if dripleaf::member(expected) {
                    dripleaf::refresh(&mut patch, chunks, power, pos, &state, true)?;
                } else if eyeblossom::scheduled(expected) {
                    precipitation::with_level_random(|r| {
                        eyeblossom::tick(&mut patch, pos, &state, r, true)
                    })?;
                } else {
                    leaves::update_distance(&mut patch, pos, &state)?;
                }
            }
        }
        patch
            .finish(chunks)?
            .publish(self.sim, chunks, ground, self.flow, Some(power))?;
        flush_scheduled(chunks, power, self.sim, ground, self.flow)
    }
}

pub(super) fn tick(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    live: &TickWorld,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    random: &mut Option<FastRandom>,
) -> io::Result<()> {
    const ACTIVATIONS_PER_TICK: usize = 4;

    let speed = sim.clock.rules().random_tick_speed;
    let mut activations = 0;
    let mut keys = Vec::new();
    let mut support = Vec::new();
    let mut changed = Vec::new();
    let mut fire_vetoes = HashMap::new();
    chunks.farm_active.retain(|key| {
        let Some(loaded) = chunks.visible.get_mut(key) else {
            return false;
        };
        if !live.tick_readiness(*key).is_some_and(|s| {
            matches!(
                s.status,
                FullChunkStatus::EntityTicking | FullChunkStatus::BlockTicking
            )
        }) {
            loaded.farm.ticking = false;
        }
        loaded.farm.ticking
    });
    for &key in chunks.ticking_keys().iter() {
        let Some(loaded) = chunks.visible.get_mut(&key) else {
            continue;
        };
        if !loaded.editable || (loaded.copied && !ground.in_place_java) {
            continue;
        }
        let status = live.tick_readiness(key).map(|s| s.status);
        if !matches!(
            status,
            Some(FullChunkStatus::EntityTicking | FullChunkStatus::BlockTicking)
        ) {
            loaded.farm.ticking = false;
            continue;
        }
        if loaded.writing.strong_count() != 0 {
            continue;
        }
        if !loaded.farm.ticking {
            if activations == ACTIVATIONS_PER_TICK {
                continue;
            }
            Local::activate(&loaded.chunk.read().unwrap(), &mut support);
            loaded.farm.ticking = true;
            chunks.farm_active.insert(key);
            activations += 1;
        }
        changed.append(&mut loaded.farm.changed);
        // These apply only to this support pass, including activation.
        if !loaded.farm.fire_vetoes.is_empty() {
            fire_vetoes.extend(loaded.farm.fire_vetoes.drain());
        }
        loaded.farm.pending.clear();
        if speed > 0 && status == Some(FullChunkStatus::EntityTicking) {
            keys.push(key);
        }
    }
    if keys.is_empty() && support.is_empty() && changed.is_empty() {
        return Ok(());
    }
    let mut patch = None;
    if !support.is_empty() || !changed.is_empty() {
        for &p in &changed {
            for pos @ [x, y, z] in [offset(p, 0), p] {
                // Only an edit directly above or a new placement can
                // change the snowy property. These share the same chunk.
                let loaded = &chunks[&cell(pos)];
                let chunk = loaded.chunk.read().unwrap();
                if let Some(state) = chunk.block(x, y, z)
                    && (grass::ticks(state) || *state.name() == "minecraft:podzol")
                {
                    let state = state.clone();
                    drop(chunk);
                    let staged = patch.get_or_insert_with(|| Patch::for_tick(sim, chunks, ground));
                    grass::update_shape(staged, pos, &state)?;
                }
            }
        }
        let mut seen = HashSet::new();
        let neighbors = changed
            .into_iter()
            .flat_map(|p| (0..6).map(move |face| offset(p, face)).chain([p]));
        for pos @ [x, y, z] in neighbors.chain(support) {
            if !seen.insert(pos) {
                continue;
            }
            let Some(loaded) = chunks.get_mut(&cell(pos)) else {
                continue;
            };
            if !loaded.editable || (loaded.copied && !ground.in_place_java) {
                continue;
            }
            if !loaded.farm.ticking || loaded.writing.strong_count() != 0 {
                // A scheduled check belongs to the destination chunk.
                loaded.farm.changed(pos);
                continue;
            }
            if loaded
                .chunk
                .read()
                .unwrap()
                .block(x, y, z)
                .is_some_and(plant::needs_support)
            {
                let staged = patch.get_or_insert_with(|| Patch::for_tick(sim, chunks, ground));
                if !fire::replayed_veto(staged, pos, &mut fire_vetoes) {
                    staged.check_support(pos)?;
                }
            }
        }
    }
    keys.sort_unstable();
    for key in keys {
        if random.is_none() {
            *random = Some(FastRandom::new(
                getrandom::u64().map_err(io::Error::other)? as i64
            ));
        }
        let rng = random.as_mut().unwrap();
        precipitation::tick(&mut patch, sim, chunks, ground, key, speed, rng)?;
        // Both scheduled ticks and precipitation may have changed which
        // blocks are eligible for this section's random ticks.
        let loaded = chunks.get_mut(&key).unwrap();
        let snapshot = patch
            .as_ref()
            .and_then(|p| p.terrain.get(&key))
            .cloned()
            .unwrap_or_else(|| loaded.chunk.read().unwrap().clone());
        let mut index = std::mem::take(&mut loaded.farm.index);
        index.tick(&snapshot, speed, rng, |pos, random| {
            let staged = patch.get_or_insert_with(|| Patch::for_tick(sim, chunks, ground));
            let Some(state) = staged.block(pos) else {
                return Ok(false);
            };
            if *state.name() == "minecraft:farmland" {
                soil::random_tick(staged, pos, &state)?;
            } else if grass::ticks(&state) {
                grass::random_tick(staged, pos, &state, random)?;
            } else if *state.name() == DRIED_GHAST {
                dried_ghast::random_tick(staged, pos, &state);
            } else if eyeblossom::ticks(&state) {
                eyeblossom::tick(staged, pos, &state, random, false)?;
            } else if *state.name() == "minecraft:snow" {
                snow::random_tick(staged, pos, &state)?;
            } else if *state.name() == turtle::EGGS {
                turtle::random_tick(staged, pos, &state, random)?;
            } else if *state.name() == sniffer::ID {
                sniffer::random_tick(staged, pos, &state, random)?;
            } else if ore::lit(&state) {
                ore::random_tick(staged, pos, &state)?;
            } else if *state.name() == "minecraft:ice" {
                frost::melt(staged, pos, &state)?;
            } else if *state.name() == dripstone::POINTED {
                let timers = &mut chunks.get_mut(&key).unwrap().farm.timers;
                dripstone::random_tick(staged, pos, random, timers)?;
            } else if *state.name() == amethyst::BUDDING {
                amethyst::random_tick(staged, pos, random)?;
            } else if *state.name() == "minecraft:nether_portal" {
                if let Some(chunk) = staged.terrain.get(&key)
                    && let Some(mob) = sim.portal_spawn(pos, chunk, random)?
                {
                    staged.batch.block_spawns.push(mob);
                }
            } else if *state.name() == "minecraft:lava" {
                // PaperHooks.configFixMC224294 is true. LiquidBlock does
                // the one fluid draw here, with no second fluid pass.
                fire::lava_tick(staged, pos, random)?;
            } else if leaves::is_leaf(&state) {
                leaves::random_tick(staged, pos, &state)?;
            } else if saplings::ticks(&state) {
                saplings::random_tick(staged, pos, &state, random)?;
            } else if *state.name() == "minecraft:sweet_berry_bush" {
                berries::random_tick(staged, pos, &state, random)?;
            } else if let Some(metal) = copper::weathering(&state) {
                copper::random_tick(staged, chunks, pos, &state, metal, random)?;
            } else {
                crops::random_tick(staged, pos, &state, random)?;
            }
            Ok(staged.block(pos).as_ref().is_some_and(index::eligible))
        })?;
        chunks.get_mut(&key).unwrap().farm.index = index;
    }
    if let Some(patch) = patch {
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, None)?;
    }
    Ok(())
}

// PotionItem.useOn is inherited by both throwable variants. The ordinary
// bottle alone has USE_REMAINDER, which the player applies after publication.
pub(in crate::play) fn makes_mud(clicked: &BlockState, face: usize, held: &Item) -> bool {
    (1..6).contains(&face) && water_to_mud(clicked, held)
}

fn water_to_mud(clicked: &BlockState, held: &Item) -> bool {
    matches!(
        clicked.name().to_string_lossy().as_str(),
        "minecraft:dirt" | "minecraft:coarse_dirt" | "minecraft:rooted_dirt"
    ) && held
        .stack_size(1)
        .is_some_and(|max| (1..=max).contains(&held.count))
        && matches!(
            held.id.as_str(),
            "minecraft:potion" | "minecraft:splash_potion" | "minecraft:lingering_potion"
        )
        && held.is_water_potion()
}

pub(in crate::play) enum FarmAction {
    Use(BlockPlacement),
    Pick(Pos),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::play) enum FarmResult {
    Pass,
    Denied,
    Till,
    Trim,
    Mud,
    MudCancelled,
    Copper(CopperUse),
    Plant(Pos),
    Bonemeal,
    WaterPlant(Pos),
    BonemealCancelled,
    Harvest,
    HarvestCancelled,
}

#[cfg(all(test, target_os = "linux"))]
pub(in crate::play) fn java_gameplay_fixture(
    root: &Path,
    configure: impl FnOnce(&mut ChunkData) -> io::Result<()>,
) -> io::Result<std::path::PathBuf> {
    use crate::storage::{Compression, RegionChunk, RegionFile, replace_inline};

    let region = super::tests::java_world(root);
    let key = ChunkPos::new(-1, 0);
    let mut chunk = RegionFile::open(&region, key.into())?
        .read_chunk(key)?
        .unwrap();
    configure(&mut chunk)?;
    replace_inline(
        &region,
        RegionChunk {
            chunk: key,
            timestamp: 125,
            compression: Compression::Gzip,
            bytes: &crate::nbt::write_file(&chunk.into_nbt()).map_err(io::Error::other)?,
        },
    )?;
    Ok(region.join("r.-1.0.mca"))
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn mounted_farming_ticks_and_preserves_donor_terrain() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let copy = tempfile::tempdir()?;
    const WHEAT: Pos = [-6, 65, 8];
    let region = java_gameplay_fixture(root.path(), |chunk| {
        chunk
            .set_block(
                WHEAT[0],
                WHEAT[1],
                WHEAT[2],
                BlockState::new("minecraft:wheat").with_property("age", "0"),
            )
            .map_err(io::Error::other)?;
        Ok(())
    })?;
    let original = std::fs::read(&region)?;
    let donor_copy = copy.path().join("copy");
    crate::level::copy_world(root.path(), &donor_copy)?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let settings = PlaySettings::default();
    for mounted in [false, true] {
        let directory = if mounted { root.path() } else { &donor_copy };
        let (mut world, executor) = if mounted {
            World::open_java(crate::level::MountedJava::primary(directory)?, &settings)?
        } else {
            World::open(directory, settings.rate)?
        };
        assert!(world.copied());
        assert_eq!(world.in_place_java(), mounted);
        world.registry = Some(registry.clone());
        world.install_ground(
            directory,
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(crate::play::time::Time::start(
            directory, &registry, &world, None,
        )?);
        let roster = Roster::default();
        world.install_mobs(
            directory,
            registry.clone(),
            roster.entities(),
            &settings,
            false,
        )?;
        let center = cell(WHEAT);
        let (view, _) = world.watch(center)?;
        if mounted {
            let deadline = Instant::now() + Duration::from_secs(5);
            while view
                .block(WHEAT)
                .is_some_and(|state| *state.name() == "minecraft:wheat")
            {
                assert!(
                    Instant::now() < deadline,
                    "unsupported wheat survived the mounted farming tick"
                );
                world.call(center, |_| ())?;
            }
            assert!(
                view.block(WHEAT)
                    .is_some_and(|state| registry.is_air(&state))
            );
        } else {
            for _ in 0..3 {
                world.call(center, |_| ())?;
            }
            assert!(
                view.block(WHEAT)
                    .is_some_and(|state| *state.name() == "minecraft:wheat")
            );
            assert_eq!(std::fs::read(&region)?, original);
        }
        drop(view);
        executor.shutdown().unwrap();
    }
    Ok(())
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn committed_shear_and_rebound_reach_sculk_listeners() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    world.install_mobs(
        root.path(),
        registry.clone(),
        Roster::default().entities(),
        &PlaySettings::default(),
        false,
    )?;
    world.install_circuit(false, 1_000_000, None);
    let (_view, _) = world.watch(CENTER)?;
    let mobs = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = mobs.get().unwrap();
        let a = [38, 66, 40];
        let b = [44, 66, 50];
        let sensor = "minecraft:sculk_sensor";
        for pos @ [x, y, z] in [a, b] {
            let loaded = chunks.get_mut(&cell(pos)).unwrap();
            loaded.circuit.invalidate_sensors();
            let mut data = loaded.chunk.write().unwrap();
            let data = Arc::make_mut(&mut data);
            data.set_block(
                x,
                y,
                z,
                BlockState::new(sensor)
                    .with_property("sculk_sensor_phase", "inactive")
                    .with_property("waterlogged", "false")
                    .with_property("power", "0"),
            )
            .map_err(io::Error::other)?;
            circuit::new_sensor(data, pos, sensor)?;
        }

        Batch {
            shearing: vec![([39, 66, 40], None)],
            ..Default::default()
        }
        .publish(sim, chunks, ground.get().unwrap(), None, None)?;
        let origin = [45.5, 66.5, 50.5];
        let item = GroundItem::new(
            1,
            [1; 16],
            Item::new("stone", 1)?,
            origin,
            [0.; 3],
            &registry,
        )?;
        circuit::bounce(
            chunks,
            sim,
            [45, 65, 50],
            origin,
            crate::play::PlateEntity::Item(Box::new(item)),
        );

        for (pos, name, frequency) in [(a, "minecraft:shear", 6), (b, "minecraft:bounce", 2)] {
            let data = chunks[&cell(pos)].chunk.read().unwrap();
            let fields = data.tile_record(pos, sensor)?;
            let Some(Tag::Compound(listener)) = fields.get("listener") else {
                panic!("missing listener at {pos:?}");
            };
            let Some(Tag::Compound(selector)) = listener.get("selector") else {
                panic!("no vibration reached the listener at {pos:?}");
            };
            let Some(Tag::Compound(event)) = selector.get("event") else {
                panic!("missing selected vibration at {pos:?}");
            };
            assert_eq!(event.get("game_event"), Some(&Tag::String(name.into())));
            assert_eq!(circuit::frequency(name), frequency);
        }
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn natural_egg_transitions_publish_only_after_approved_changes() -> io::Result<()> {
    use crate::random::{LegacyRandomSource, RandomSource};

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
        crate::registry::VANILLA_SNAPSHOT,
    ))?);
    let (send, events) = std::sync::mpsc::channel();
    let pos = [40, 76, 40];
    let settings = PlaySettings {
        form_events: Some(Arc::new({
            let attempts = std::sync::atomic::AtomicUsize::new(0);
            move |event| {
                (event.pos != pos
                    || attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed) > 0)
                    .then_some(event.new)
            }
        })),
        game_events: Some(Arc::new(move |event| {
            if event.pos == pos && !event.listener {
                assert!(event.source.is_none());
                send.send((
                    event.name,
                    event.chunk.block(pos[0], pos[1], pos[2]).cloned(),
                ))
                .unwrap();
            }
            Some(event.radius)
        })),
        ..Default::default()
    };
    let (mut world, executor) = World::configured(root.path(), &settings)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(root.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    world.install_circuit(false, 1_000_000, None);
    let (view, _) = world.watch(CENTER)?;
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    let egg = |hatch: &str| {
        BlockState::new("minecraft:turtle_egg")
            .with_property("eggs", "1")
            .with_property("hatch", hatch)
    };
    let seed = (0..100_000)
        .find(|&seed| LegacyRandomSource::new(seed).next_float() < 0.002)
        .unwrap();
    assert!(world.set_block(&view, [40, 74, 40], BlockState::new("minecraft:stone"))?);
    assert!(world.set_block(&view, [40, 75, 40], BlockState::new("minecraft:sand"))?);
    for (hatch, expected) in [
        ("0", None),
        ("0", Some(("minecraft:block_change", egg("1")))),
        (
            "2",
            Some(("minecraft:block_destroy", BlockState::new("minecraft:air"))),
        ),
    ] {
        let state = egg(hatch);
        if view.block(pos).as_ref() != Some(&state) {
            assert!(world.set_block(&view, pos, state.clone())?);
        }
        let expected_event = expected.as_ref().map(|(name, _)| *name);
        let residents = world.mobs.clone();
        let ground = world.ground.clone();
        world.call(CENTER, move |chunks| -> io::Result<()> {
            let sim = residents.get().unwrap();
            let ground = ground.get().unwrap();
            let mut patch = Patch::new(sim, chunks, ground);
            assert_eq!(patch.block(pos), Some(state.clone()));
            assert_eq!(
                patch.block([40, 75, 40]),
                Some(BlockState::new("minecraft:sand"))
            );
            turtle::random_tick(&mut patch, pos, &state, &mut LegacyRandomSource::new(seed))?;
            assert_eq!(
                patch.batch.vibrations.first().map(|(_, event, _)| *event),
                expected_event
            );
            patch
                .finish(chunks)?
                .publish(sim, chunks, ground, None, None)
        })??;
        if let Some((event, state)) = expected {
            assert_eq!(events.try_recv().unwrap(), (event, Some(state)));
        }
        assert!(events.try_recv().is_err());
    }
    executor.shutdown().unwrap();
    Ok(())
}
