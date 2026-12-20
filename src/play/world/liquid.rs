//! Run fluid changes on the chunk owner, with no implicit chunk loads.
//! Live delays follow region time even outside ticking range. Saved delays
//! stay relative until first activation, without an absolute epoch to migrate.
use super::level_ticks::{Next, TickIndex};
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::fluids::containers::Reason;
use crate::fluids::{FluidSettings, FluidTick, FluidTicks, FluidUpdate, Fluids};
use crate::gamerules::GameRules;
use crate::loot::LootTables;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicI64;

mod form;
#[cfg(test)]
mod order;
mod post;

const LIMIT: usize = 65_536;

// LiquidBlockContainer.placeLiquid has block-specific effects.
// Player buckets, dispensers and ordinary fluid ticks share the same cue.
pub(super) fn waterlogging_sound(old: &BlockState, new: &BlockState) -> Option<&'static str> {
    if old.name() != new.name()
        || !new.property("waterlogged").is_some_and(|v| *v == "true")
        || old.property("waterlogged").is_some_and(|v| *v == "true")
    {
        return None;
    }
    if *old.name() == farming::DRIED_GHAST {
        return Some("minecraft:block.dried_ghast.place_in_water");
    }
    if !new.property("lit").is_some_and(|v| *v == "false") {
        return None;
    }
    if crate::chunk::Campfire::block(old) && crate::chunk::Campfire::lit(old) {
        Some("minecraft:entity.generic.extinguish_fire")
    } else if old.property("candles").is_some() && old.property("lit").is_some_and(|v| *v == "true")
    {
        Some("minecraft:block.candle.extinguish")
    } else {
        None
    }
}

pub(super) fn waterlogging_feedback(
    chunks: &mut Chunks,
    power: &circuit::Simulation,
    registry: &RegistrySnapshot,
    pos: [i32; 3],
    cue: &str,
) {
    if let Some(loaded) = chunks.get(&chunk(pos))
        && let Some(sound) = registry.id("minecraft:sound_event", cue)
    {
        loaded.effects.block_sound(pos, sound, 1., 1., None);
    }
    if cue != "minecraft:block.dried_ghast.place_in_water" {
        power.game_event(
            chunks,
            pos.map(|n| f64::from(n) + 0.5),
            "minecraft:block_change",
            None,
        );
    }
}

// Both scheduled ticks and generation post-processing use tick_with_form.
// Keep the source tick until its staged placements have been approved.
pub(super) struct FlowTables {
    tables: Arc<Fluids>,
    world: crate::level::BuiltinDimension,
    events: Option<BlockFromToEvents>,
    level_events: Option<BlockLevelEvents>,
}

impl std::ops::Deref for FlowTables {
    type Target = Arc<Fluids>;

    fn deref(&self) -> &Self::Target {
        &self.tables
    }
}

impl FlowTables {
    fn tick_with_form(
        &self,
        registry: &RegistrySnapshot,
        settings: &FluidSettings,
        tick: FluidTick,
        random: &mut impl crate::random::RandomSource,
        block: impl FnMut(i32, i32, i32) -> Option<u32>,
        form: &impl Fn(crate::fluids::FluidChange, &[crate::fluids::FluidChange]) -> Option<u32>,
    ) -> io::Result<FluidUpdate> {
        let mut update = self
            .tables
            .tick_with_form(registry, settings, tick, random, block, form)?;
        // FlowingFluid updates its own level before spreading. A veto also
        // cancels every dependent placement, wash, sound and scheduled tick.
        if let Some(handler) = &self.level_events
            && let Some(change) = update.changes.first_mut()
            && change.pos == tick.pos
        {
            let proposed = change.new;
            let Some(next) = handler(BlockLevelChange {
                world: self.world,
                pos: tick.pos,
                state: proposed,
            })
            .filter(|&id| {
                registry
                    .block_metadata(id)
                    .is_some_and(|m| !m.has_block_entity)
            }) else {
                return Ok(FluidUpdate::default());
            };
            if next != proposed {
                // Discard downstream calculations based on the superseded
                // level. The replacement gets its own fresh flow evaluation.
                change.new = next;
                let mut edited = FluidUpdate::default();
                if next != change.old {
                    edited.changes.push(*change);
                }
                if let Some(fluid) = self.tables.state(next) {
                    edited.ticks.push(FluidTick::new(
                        tick.pos,
                        fluid.kind,
                        fluid.kind.delay(settings),
                    ));
                }
                return Ok(edited);
            }
        }
        if let Some(handler) = &self.events {
            filter_spread(&mut update, self.world, tick.pos, handler, |id| {
                let Some(fluid) = self.tables.state(id) else {
                    return Ok(None);
                };
                state(registry, self.tables.block(fluid)?).map(Some)
            })?;
        }
        Ok(update)
    }
}

fn filter_spread(
    update: &mut FluidUpdate,
    world: crate::level::BuiltinDimension,
    from: [i32; 3],
    handler: &BlockFromToEvents,
    fluid: impl Fn(u32) -> io::Result<Option<BlockState>>,
) -> io::Result<()> {
    let mut blocked = Vec::new();
    // The evaluator appends immediate hardening reactions after each placement,
    // before evaluating the next direction. A veto also suppresses those edits.
    let mut cancelled = false;
    for change in &update.changes {
        let to = change.pos;
        if let Some(block) = fluid(change.new)? {
            cancelled = to != from
                && !handler(BlockFromToEvent {
                    world,
                    from,
                    to,
                    block,
                });
        }
        if cancelled {
            blocked.push(to);
        }
    }
    // Remove dependent hardening, drops and ticks before any are published.
    if !blocked.is_empty() {
        update.changes.retain(|c| !blocked.contains(&c.pos));
        update.washed.retain(|c| !blocked.contains(&c.pos));
        if update.changes.is_empty() {
            update.ticks.clear();
        } else {
            update.ticks.retain(|t| !blocked.contains(&t.pos));
        }
        update.fizz.retain(|p| !blocked.contains(p));
    }
    Ok(())
}

pub(super) struct Simulation {
    pub(super) tables: FlowTables,
    post_mode: Option<crate::config::FluidPostProcessingMode>,
    reload: Arc<reload::LiveConfig>,
    forms: Option<(Weak<TickWorld>, FormEvents)>,
    time: Option<time::Time>,
    loot: Option<Arc<LootTables>>,
    dirty: Arc<Dirty>,
    next_tick_order: Arc<AtomicI64>,
    pub(super) circuit: Arc<std::sync::OnceLock<circuit::Simulation>>,
}

#[derive(Default)]
pub(super) struct Queue {
    now: i64,
    ticks: FluidTicks,
    pub(super) registration: Option<i64>,
    unpacked: bool,
    pub(super) awaiting_posts: bool,
}

impl Queue {
    pub(super) fn needs_clock(&self) -> bool {
        !self.ticks.is_empty() || self.registration.is_some()
    }

    fn schedule(&mut self, tick: FluidTick, counter: &AtomicI64) -> bool {
        let order = counter.fetch_add(1, Ordering::Relaxed);
        if !self.ticks.schedule_ordered(self.now, tick, order) {
            return false;
        }
        self.registration.get_or_insert(order);
        true
    }
}

/// Owners advance each eligible clock once, then dispatch after block ticks.
pub(super) struct Ready(Vec<ChunkPos>);

impl Ready {
    fn collect(&self, chunks: &mut Chunks, index: &mut TickIndex, limit: usize) -> Vec<FluidTick> {
        // Include requests made by the block pass, before selecting the
        // first head. Unloaded chunks stop competing. Suspended ones keep
        // their slots and deadlines but cannot enter this tick's heap.
        index.sync(chunks, |loaded| loaded.liquid.as_ref()?.registration);
        let mut eligible = HashMap::new();
        for key in &self.0 {
            let queue = chunks[key].liquid.as_ref().unwrap();
            if let Some(order) = queue.ticks.due_order(queue.now) {
                eligible.insert(*key, order);
            }
        }
        index.drain(eligible, limit, |key| {
            let queue = chunks.get_mut(&key).unwrap().liquid.as_mut().unwrap();
            let tick = queue.ticks.pop_due(queue.now).unwrap();
            let next = if let Some(order) = queue.ticks.due_order(queue.now) {
                Next::Due(order)
            } else if queue.ticks.is_empty() {
                queue.registration = None;
                Next::Empty
            } else {
                Next::Future
            };
            (tick, next)
        })
    }
}

impl Loaded {
    pub(super) fn schedule_trapdoor_water(
        &mut self,
        pos: [i32; 3],
        dirty: &Dirty,
        counter: &AtomicI64,
    ) -> io::Result<()> {
        use crate::fluids::{FluidKind, FluidTick};
        let water = FluidKind::Water;
        let tick = FluidTick::new(pos, water, water.delay(&FluidSettings::default()));
        let queue = self.queue()?;
        if queue.schedule(tick, counter) {
            self.flush_ticks(chunk(pos), dirty)?;
        }
        Ok(())
    }

    fn queue(&mut self) -> io::Result<&mut Queue> {
        if self.liquid.is_none() {
            let mut queue = Queue::default();
            queue.ticks.register_chunk(&self.chunk.read().unwrap())?;
            self.liquid = Some(queue);
        }
        Ok(self.liquid.as_mut().unwrap())
    }

    fn flush_ticks(&mut self, key: ChunkPos, dirty: &Dirty) -> io::Result<()> {
        if let Some(queue) = &mut self.liquid
            && queue.ticks.is_dirty(queue.now)
        {
            let mut snapshot = self.chunk.write().unwrap();
            queue
                .ticks
                .save_chunk(Arc::make_mut(&mut snapshot), queue.now)?;
            drop(snapshot);
            dirty.mark(key, self);
        }
        Ok(())
    }
}

fn chunk([x, _, z]: [i32; 3]) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn block(registry: &RegistrySnapshot, chunks: &Chunks, x: i32, y: i32, z: i32) -> Option<u32> {
    let loaded = chunks.get(&chunk([x, y, z]))?;
    if !loaded.editable || loaded.writing.strong_count() != 0 {
        return None;
    }
    registry.block_id(loaded.chunk.read().unwrap().block(x, y, z)?)
}

pub(super) fn state(registry: &RegistrySnapshot, id: u32) -> io::Result<BlockState> {
    let s = registry
        .block_state(id)
        .ok_or_else(|| invalid("missing fluid block state"))?;
    Ok(s.pairs()
        .fold(BlockState::new(s.name.as_str()), |state, (key, value)| {
            state.with_property(key, value)
        }))
}

/// Rebuild a listener's snapshot from the live registry. A cauldron
/// exchange cannot install an unrelated block or a block entity.
pub(super) fn approved_cauldron(
    registry: &RegistrySnapshot,
    old: &BlockState,
    proposed: &BlockState,
) -> Option<BlockState> {
    if !crate::fluids::containers::is_cauldron(proposed) {
        return None;
    }
    let id = registry.block_id(proposed)?;
    if registry.block_id(old) == Some(id) {
        return Some(old.clone());
    }
    state(registry, id).ok()
}

impl World {
    /// Recheck the fluid above the clicked cauldron after acquiring the
    /// same owner and file guard used to commit the bucket change.
    pub(super) fn can_empty_bucket(
        loaded: &Loaded,
        action: &events::BucketEdit,
    ) -> io::Result<bool> {
        use crate::fluids::containers;
        if !containers::needs_dry(&action.item) || !containers::is_cauldron(&action.clicked_state) {
            return Ok(true);
        }
        let Some(registry) = loaded.registry.as_deref() else {
            return Ok(false);
        };
        let [x, y, z] = action.clicked;
        let current = loaded.chunk.read().unwrap();
        Ok(!containers::submerged(
            registry,
            current.block(x, y + 1, z),
        )?)
    }

    /// Block sounds include the interacting player for cauldron exchanges.
    pub(in crate::play) fn cauldron_sound(&self, pos: [i32; 3], sound: u32) {
        self.effects.block_sound(pos, sound, 1., 1., None);
    }

    /// ServerPlayer.mayInteract checks spawn protection and the block
    /// position against the border. Players do not need mobGriefing.
    fn may_extinguish_at(&self, pos: [i32; 3], slot: &roster::Slot, game_time: i64) -> bool {
        let border = self.border_at(game_time);
        let inside = |n: i32, center: f64| {
            let half = border.size * 0.5;
            let low = (center - half).max(-29_999_984.);
            let high = (center + half).min(29_999_984.);
            (low..high).contains(&f64::from(n))
        };
        inside(pos[0], border.center_x)
            && inside(pos[2], border.center_z)
            && !self
                .spawn_protection
                .as_ref()
                .is_some_and(|p| p.applies(pos, slot.profile_id))
    }

    pub(in crate::play) fn melt_player_powder(
        &self,
        view: &View,
        pos: [i32; 3],
        slot: &roster::Slot,
        game_time: i64,
    ) -> io::Result<bool> {
        if (self.copied() && !self.in_place_java())
            || !visible(view.center, chunk(pos))
            || !self.may_extinguish_at(pos, slot, game_time)
        {
            return Ok(false);
        }
        let source = EntityChangeSource::Player(slot.profile_id);
        let live = self.live.clone();
        let mobs = self.mobs.clone();
        let ground = self.ground.clone();
        let liquid = self.liquid.clone();
        self.call(view.center, move |chunks| {
            let (Some(sim), Some(items)) = (mobs.get(), ground.get()) else {
                return Ok(false);
            };
            sim.melt_powder(chunks, &live, items, liquid.get(), source, pos)
        })?
    }

    pub(in crate::play) fn extinguish_cauldron(
        &self,
        view: &View,
        pos: [i32; 3],
        expected: BlockState,
        level: u8,
        slot: &roster::Slot,
        game_time: i64,
    ) -> io::Result<bool> {
        if !self.may_extinguish_at(pos, slot, game_time) {
            return Ok(false);
        }
        self.use_bottle(
            view,
            pos,
            expected,
            crate::fluids::containers::lowered_cauldron(level),
            slot,
            Reason::Extinguish,
        )
    }

    /// Bottles, washing and extinguishing change a cauldron level without
    /// bucket, break or placement hooks. Reject a stale level on the owner.
    pub(in crate::play) fn use_bottle(
        &self,
        view: &View,
        pos: [i32; 3],
        expected: BlockState,
        next: BlockState,
        slot: &roster::Slot,
        reason: Reason,
    ) -> io::Result<bool> {
        self.compare_and_set(
            view,
            pos,
            expected,
            next,
            slot,
            events::Action::Bottle(reason),
        )
    }

    #[cfg(test)]
    pub(in crate::play) fn install_fluids(&self, tables: Arc<Fluids>) {
        self.install_fluids_with_forms(tables, None);
    }

    pub(in crate::play) fn install_fluids_with_forms(
        &self,
        tables: Arc<Fluids>,
        forms: Option<FormEvents>,
    ) {
        if !self.save.is_copy() || self.in_place_java() {
            let _ = self.liquid.set(Simulation {
                tables: FlowTables {
                    tables: tables.for_dimension(self.dimension()),
                    world: self.dimension(),
                    events: self.block_from_to_events.clone(),
                    level_events: self.fluid_level_change_events.clone(),
                },
                post_mode: self.fluid_post_processing,
                reload: self.reload.clone(),
                forms: forms.map(|handler| (Arc::downgrade(&self.live), handler)),
                time: self.time.clone(),
                loot: self.loot.clone(),
                dirty: self.dirty.clone(),
                next_tick_order: self.next_tick_order.clone(),
                circuit: self.circuit.clone(),
            });
        }
    }
}

impl Simulation {
    fn rules(&self) -> (GameRules, FluidSettings) {
        let rules = self
            .time
            .as_ref()
            .map(time::Time::rules)
            .unwrap_or_default();
        (
            rules,
            FluidSettings {
                fast_lava: self.tables.fast_lava(),
                water_source_conversion: rules.water_source_conversion,
                lava_source_conversion: rules.lava_source_conversion,
                ..Default::default()
            },
        )
    }

    /// Notify only after a successful external write. The fluid evaluator
    /// already simulates notifications for changes made during a flow.
    pub(super) fn notify(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        at: [i32; 3],
    ) -> io::Result<()> {
        let (rules, settings) = self.rules();
        let registry = &ground.registry;
        let update = self.tables.neighbor_update_with_form(
            registry,
            &settings,
            at,
            |x, y, z| block(registry, chunks, x, y, z),
            &|change, earlier| self.form(registry, chunks, change, earlier),
        )?;
        if !update.is_empty() {
            let mut touched = Vec::new();
            self.apply(chunks, ground, update, rules.block_drops, &mut touched)?;
            self.flush(chunks, touched)?;
        }
        Ok(())
    }

    /// Age only work present before scheduled blocks run. Leave due requests
    /// in place so a block callback scheduling the same fluid sees a duplicate.
    pub(super) fn begin_tick(&self, chunks: &mut Chunks, live: &TickWorld) -> io::Result<Ready> {
        self.prepare(chunks, |key| {
            live.tick_readiness(key).map_or((false, 0), |s| {
                (
                    matches!(
                        s.status,
                        FullChunkStatus::EntityTicking | FullChunkStatus::BlockTicking
                    ),
                    s.tick_activation,
                )
            })
        })
    }

    fn prepare(
        &self,
        chunks: &mut Chunks,
        status: impl Fn(ChunkPos) -> (bool, u64),
    ) -> io::Result<Ready> {
        let mut active = Vec::new();
        let mut inactive = Vec::new();
        let mut activations = Vec::new();
        let mut writing = Vec::new();
        let clocks = chunks.clocks();
        for &key in clocks.iter().chain(&chunks.dormant_keys()) {
            let visible = chunks.contains_key(&key);
            let loaded = chunks.clock(key);
            if loaded.writing.strong_count() != 0 {
                // Unpack in promotion order. The writable filter below
                // still protects this column's clock, dispatch and NBT.
                writing.push(key);
            }
            if !loaded.editable {
                continue;
            }
            let queue = loaded.queue()?;
            if queue.ticks.is_empty() {
                continue;
            }
            // The holder may have been promoted by an incoming view's
            // ticket before the connection worker finished loading its edge.
            // Existing live requests still age through the inactive path.
            let (ticking, activation) = if queue.awaiting_posts {
                (false, 0)
            } else {
                status(key)
            };
            let starting = !queue.unpacked && activation != 0;
            if starting {
                activations.push((activation, key));
            }
            if visible && ticking {
                active.push(key);
            } else if starting || queue.ticks.next_due().is_some() {
                inactive.push(key);
            }
        }
        // A first promotion unpacks saved delays even if the chunk was
        // suspended again before dispatch. Never reset an existing deadline.
        activations.sort_unstable();
        for (_, key) in activations {
            let queue = chunks.clock(key).queue()?;
            queue.unpacked = true;
            queue.ticks.unpack(key, queue.now);
            queue
                .registration
                .get_or_insert_with(|| self.next_tick_order.fetch_add(1, Ordering::Relaxed));
        }
        // Never turn a transient write lock into an impermeable wall.
        let writable = |key: &ChunkPos| {
            !writing
                .iter()
                .any(|p| p.x.abs_diff(key.x) <= 1 && p.z.abs_diff(key.z) <= 1)
        };
        active.retain(writable);
        for key in &active {
            let queue = chunks.get_mut(key).unwrap().queue()?;
            queue.now = queue.now.wrapping_add(1);
        }
        // tickCheck guards dispatch alone. Fresh requests in a non-ticking
        // container count down alongside any previously unpacked entries.
        for key in inactive.into_iter().filter(writable) {
            let loaded = chunks.clock(key);
            let queue = loaded.queue()?;
            queue.now = queue.now.wrapping_add(1);
            loaded.flush_ticks(key, &self.dirty)?;
        }
        Ok(Ready(active))
    }

    pub(super) fn tick(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        ready: Ready,
        index: &mut TickIndex,
    ) -> io::Result<()> {
        let due = ready.collect(chunks, index, LIMIT);
        let mut touched = ready.0;
        if !due.is_empty() {
            // Collect before applying so a newly scheduled request cannot
            // be drained on the same owner tick.
            let (rules, settings) = self.rules();
            let registry = &ground.registry;
            // LavaFluid.getSpreadDelay draws from Level.getRandom().
            farming::precipitation::with_level_random(|random| {
                for tick in due {
                    let update = self.flow_tick(chunks, registry, &settings, tick, random)?;
                    self.apply(chunks, ground, update, rules.block_drops, &mut touched)?;
                }
                Ok(())
            })?;
        }
        self.flush(chunks, touched)
    }

    pub(super) fn schedule_placed(
        &self,
        chunks: &mut Chunks,
        ticks: Vec<FluidTick>,
    ) -> io::Result<()> {
        let mut touched = BTreeSet::new();
        for tick in ticks {
            if self.schedule(chunks, tick)? {
                touched.insert(tick.chunk());
            }
        }
        self.flush(chunks, touched.into_iter().collect())
    }

    fn schedule(&self, chunks: &mut Chunks, tick: FluidTick) -> io::Result<bool> {
        let loaded = chunks
            .get_mut(&tick.chunk())
            .ok_or_else(|| invalid("scheduled fluid outside owner"))?;
        Ok(loaded.queue()?.schedule(tick, &self.next_tick_order))
    }

    fn apply(
        &self,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        update: FluidUpdate,
        block_drops: bool,
        touched: &mut Vec<ChunkPos>,
    ) -> io::Result<()> {
        let registry = &ground.registry;
        if block_drops
            && let Some(loot) = &self.loot
            && !update.washed.is_empty()
        {
            let mut random = reward_random()?;
            for washed in update.washed {
                let removed = state(registry, washed.old)?;
                if let Some(items) = loot.drops_with_random(registry, &removed, None, &mut random)
                    && !items.is_empty()
                {
                    ground.publish(ground.prepare(
                        chunks,
                        ground::Source::Block(washed.pos),
                        items,
                    )?);
                }
            }
        }
        for change in &update.changes {
            let [x, y, z] = change.pos;
            let key = chunk(change.pos);
            if block(registry, chunks, x, y, z) != Some(change.old) {
                return Err(invalid("fluid target changed during owner tick"));
            }
            let new = state(registry, change.new)?;
            let loaded = chunks.get_mut(&key).unwrap();
            let old = {
                let mut snapshot = loaded.chunk.write().unwrap();
                Arc::make_mut(&mut snapshot)
                    .set_block(x, y, z, new.clone())
                    .map_err(io::Error::other)?
            };
            let fizz = update.fizz.contains(&change.pos) && self.tables.state(change.new).is_none();
            loaded.broadcast(change.pos, &old, &new, fizz);
            self.dirty.mark(key, loaded);
            if let Some(cue) = waterlogging_sound(&old, &new)
                && let Some(power) = self.circuit.get()
            {
                waterlogging_feedback(chunks, power, registry, change.pos, cue);
            }
        }
        for tick in update.ticks {
            let key = tick.chunk();
            // Flow can reach a chunk with no prior queue. Save it as well
            // without a second pass over every loaded chunk.
            if self.schedule(chunks, tick)? && touched.last() != Some(&key) {
                touched.push(key);
            }
        }
        if let Some(circuit) = self.circuit.get() {
            for change in update.changes {
                circuit.notify(chunks, ground, change.pos, Some(change.old))?;
            }
        }
        Ok(())
    }

    fn flush(&self, chunks: &mut Chunks, touched: Vec<ChunkPos>) -> io::Result<()> {
        for pos in touched {
            chunks
                .get_mut(&pos)
                .unwrap()
                .flush_ticks(pos, &self.dirty)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_data::Item;
    use crate::registry::VANILLA_SNAPSHOT;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn cancelled_spread_preserves_the_target_and_allows_other_neighbors() -> io::Result<()> {
        use crate::fluids::{FluidChange, FluidKind};
        let from = [47, 64, 40];
        let blocked = [48, 64, 40];
        let allowed = [46, 64, 40];
        let change = |pos| FluidChange {
            pos,
            old: 1,
            new: 2,
        };
        let mut update = FluidUpdate {
            changes: vec![
                change(from),
                change(blocked),
                FluidChange {
                    pos: [49, 64, 40],
                    old: 3,
                    new: 4,
                },
                change(allowed),
            ],
            washed: vec![change(blocked)],
            ticks: vec![FluidTick::new(blocked, FluidKind::FlowingWater, 5)],
            fizz: vec![blocked],
        };
        let handler: BlockFromToEvents = Arc::new(move |event| {
            assert_eq!(event.from, from);
            assert_ne!(event.to, from);
            assert_eq!(*event.block.name(), "minecraft:water");
            event.to != blocked
        });
        filter_spread(
            &mut update,
            crate::level::BuiltinDimension::Overworld,
            from,
            &handler,
            |id| Ok((id == 2).then(|| BlockState::new("minecraft:water"))),
        )?;
        assert_eq!(update.changes, [change(from), change(allowed)]);
        assert!(update.washed.is_empty() && update.ticks.is_empty() && update.fizz.is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "requires vanilla registry and fluids snapshots"]
    fn owner_veto_stops_downward_water_before_publication() -> io::Result<()> {
        use crate::fluids::{FluidKind, VANILLA_FLUIDS};
        const SOURCE: [i32; 3] = [40, 90, 40];
        const BELOW: [i32; 3] = [40, 89, 40];
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
        let fluids = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
        let (send, recv) = mpsc::channel();
        let settings = PlaySettings {
            block_from_to_events: Some(Arc::new(move |event| {
                let _ = send.send((event.from, event.to, TickWorld::is_worker()));
                event.to != BELOW
            })),
            ..PlaySettings::default()
        };
        let (mut world, executor) = World::configured(root.path(), &settings)?;
        world.registry = Some(registry.clone());
        world.install_ground(
            root.path(),
            registry,
            Default::default(),
            Default::default(),
        )?;
        world.install_fluids(fluids);
        let (view, _) = world.watch(CENTER)?;
        let liquid = world.liquid.clone();
        let ground = world.ground.clone();
        let before = view.block(BELOW);
        world.call(CENTER, move |chunks| -> io::Result<()> {
            let flow = liquid.get().unwrap();
            let ground = ground.get().unwrap();
            let water = state(&ground.registry, flow.tables.source_block(FluidKind::Water))?;
            let [x, y, z] = SOURCE;
            {
                let mut data = chunks[&CENTER].chunk.write().unwrap();
                Arc::make_mut(&mut data).set_block(x, y, z, water).unwrap();
            }
            flow.schedule(chunks, FluidTick::new(SOURCE, FluidKind::Water, 1))?;
            let ready = flow.prepare(chunks, |_| (true, 1))?;
            flow.tick(chunks, ground, ready, &mut TickIndex::default())
        })??;
        assert_eq!(recv.try_recv().unwrap(), (SOURCE, BELOW, true));
        assert_eq!(view.block(BELOW), before);
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires vanilla registry and fluids snapshots"]
    fn scheduled_button_release_keeps_full_trapdoor_water_delay() -> io::Result<()> {
        use crate::fluids::{FluidKind, FluidTick, VANILLA_FLUIDS};
        const BUTTON: [i32; 3] = [47, 64, 40];
        const OLDER: [i32; 3] = [38, 64, 40];
        const DOORS: [[i32; 3]; 2] = [[46, 64, 40], [48, 64, 40]];
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
        let fluids = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
        let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
        world.registry = Some(registry.clone());
        world.install_ground(dir.path(), registry, Default::default(), Default::default())?;
        world.install_fluids(fluids);
        let release: RedstoneEvents = Arc::new(|event| {
            if event.pos == BUTTON {
                // Stop the next owner pass, after dispatching fluids this tick.
                let control = event.owner.control(CENTER).unwrap();
                control.post(crate::tick::Action::Pause).unwrap();
            }
            event.new_current
        });
        world.install_circuit(false, 1_000_000, Some(release));
        let (view, _) = world.watch(CENTER)?;
        let circuit = world.circuit.clone();
        let dirty = world.dirty.clone();
        let counter = world.next_tick_order.clone();
        world.call(CENTER, move |chunks| -> io::Result<()> {
            let door = BlockState::new("minecraft:oak_trapdoor")
                .with_property("half", "bottom")
                .with_property("facing", "north")
                .with_property("open", "true")
                .with_property("powered", "true")
                .with_property("waterlogged", "true");
            let button = BlockState::new("minecraft:oak_button")
                .with_property("face", "floor")
                .with_property("facing", "north")
                .with_property("powered", "true");
            for (pos, state) in [
                (OLDER, door.clone()),
                (DOORS[0], door.clone()),
                (DOORS[1], door),
                (BUTTON, button),
            ] {
                let [x, y, z] = pos;
                let mut data = chunks[&chunk(pos)].chunk.write().unwrap();
                Arc::make_mut(&mut data).set_block(x, y, z, state).unwrap();
            }
            let loaded = chunks.get_mut(&CENTER).unwrap();
            loaded.schedule_trapdoor_water(OLDER, &dirty, &counter)?;
            loaded.schedule(BUTTON, "minecraft:oak_button", 1, 0, circuit.get().unwrap())
        })??;
        world.call(CENTER, |_| ())?;
        world.call(CENTER, |_| ())?;
        assert!(world.live.control(CENTER).unwrap().is_frozen());

        // Both an already active queue and an initially empty neighbour
        // receive a five-tick request. Only the older request aged to four.
        for pos in DOORS {
            let door = view.block(pos).unwrap();
            for key in ["open", "powered"] {
                assert_eq!(door.property(key).unwrap().to_string_lossy(), "false");
            }
            let mut saved = FluidTicks::default();
            saved.load_chunk(&view.chunk(chunk(pos)).unwrap(), 0)?;
            if chunk(pos) == CENTER {
                assert_eq!(
                    saved.drain_due(4, 1),
                    [FluidTick::new(OLDER, FluidKind::Water, 0)]
                );
            }
            assert_eq!(
                saved.drain_due(5, 1),
                [FluidTick::new(pos, FluidKind::Water, 0)]
            );
            assert!(saved.is_empty());
        }
        drop(view);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn cauldron_bottles_require_the_observed_level_and_skip_bucket_and_block_hooks() {
        let dir = tempfile::tempdir().unwrap();
        let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap()).unwrap();
        world.events = Some(Arc::new(|_| panic!("unexpected place or break")));
        world.bucket_events = Some(Arc::new(|_| panic!("unexpected bucket event")));
        let (view, _) = world.watch(CENTER).unwrap();
        let (peer, _) = world.watch(CENTER).unwrap();
        let profile = Profile {
            name: "Bottle".into(),
            id: [4; 16],
            properties: Vec::new(),
        };
        let slot = Roster::default()
            .reserve(&world, &profile)
            .unwrap()
            .unwrap();
        let at = [42, 64, 40];
        let empty = BlockState::new("minecraft:cauldron");
        let water = BlockState::new("minecraft:water_cauldron").with_property("level", "1");
        assert!(world.set_block(&view, at, empty.clone()).unwrap());
        assert!(
            world
                .use_bottle(
                    &view,
                    at,
                    empty.clone(),
                    water.clone(),
                    &slot,
                    Reason::BottleEmpty
                )
                .unwrap()
        );
        assert!(
            !world
                .use_bottle(
                    &peer,
                    at,
                    empty.clone(),
                    water.clone(),
                    &slot,
                    Reason::BottleEmpty
                )
                .unwrap()
        );
        assert_eq!(peer.block(at), Some(water.clone()));
        assert!(
            world
                .use_bottle(
                    &peer,
                    at,
                    water.clone(),
                    empty.clone(),
                    &slot,
                    Reason::BottleFill
                )
                .unwrap()
        );
        assert_eq!(view.block(at), Some(empty.clone()));
        for watcher in [&view, &peer] {
            let states = watcher
                .changes()
                .unwrap()
                .map(|u| u.state)
                .collect::<Vec<_>>();
            assert_eq!(states, [empty.clone(), water.clone(), empty.clone()]);
        }
        drop((slot, view, peer));
        executor.shutdown().unwrap();
    }

    #[test]
    #[ignore = "requires vanilla registry snapshot"]
    fn cauldron_owner_rechecks_water_before_bucket_veto_and_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let (mut world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap()).unwrap();
        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
        world.registry = Some(registry.clone());
        world
            .install_ground(dir.path(), registry, Default::default(), Default::default())
            .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let pos = [42, 64, 40];
        let above = [42, 65, 40];
        world.bucket_events = Some(Arc::new(move |event| {
            assert!(event.owner.owns(CENTER));
            assert_eq!((event.pos, event.clicked), (pos, pos));
            assert_eq!((event.hand, event.face), (1, 3));
            assert_eq!(event.item.id, "minecraft:lava_bucket");
            assert_eq!(event.result.id, "minecraft:bucket");
            if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                BucketReply::Cancel
            } else {
                BucketReply::Replace(Some(Item::new("glass_bottle", 1).unwrap()))
            }
        }));
        let (view, _) = world.watch(CENTER).unwrap();
        let profile = Profile {
            name: "Pour".into(),
            id: [3; 16],
            properties: Vec::new(),
        };
        let slot = Roster::default()
            .reserve(&world, &profile)
            .unwrap()
            .unwrap();
        let empty = BlockState::new("minecraft:cauldron");
        let lava = BlockState::new("minecraft:lava_cauldron");
        assert!(world.set_block(&view, pos, empty.clone()).unwrap());
        let pour = || {
            world
                .use_bucket(
                    &view,
                    pos,
                    empty.clone(),
                    lava.clone(),
                    &slot,
                    events::BucketEdit {
                        cauldron: Some(Reason::BucketEmpty),
                        initially_cancelled: false,
                        clicked: pos,
                        clicked_state: empty.clone(),
                        face: 3,
                        hand: 1,
                        item: Item::new("lava_bucket", 1).unwrap(),
                        result: Item::new("bucket", 1).unwrap(),
                        drops: false,
                    },
                )
                .unwrap()
        };
        let wet = BlockState::new("minecraft:oak_slab")
            .with_property("type", "bottom")
            .with_property("waterlogged", "true");
        assert!(world.set_block(&view, above, wet).unwrap());
        assert_eq!(pour(), BucketReply::Cancel);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(
            world
                .set_block(&view, above, BlockState::new("minecraft:air"))
                .unwrap()
        );
        assert_eq!(pour(), BucketReply::Cancel);
        assert_eq!(view.block(pos), Some(empty.clone()));
        assert_eq!(
            pour(),
            BucketReply::Replace(Some(Item::new("glass_bottle", 1).unwrap()))
        );
        assert_eq!(view.block(pos), Some(lava.clone()));
        assert_eq!(pour(), BucketReply::Cancel, "stale cauldron");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        drop((slot, view));
        executor.shutdown().unwrap();
    }
}
