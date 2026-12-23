//! Region-owned XP orbs. The ground index only protects short snapshot
//! reads and publishes. Each simulation step runs on the owning visitor.
use super::*;
use crate::experience::{OrbOrigin, split};

#[derive(Clone, Copy)]
pub(in crate::play::world) struct BreedingReward {
    pub pos: [f64; 3],
    pub value: i32,
    pub child: [u8; 16],
    pub breeder: Option<[u8; 16]>,
}

pub(in crate::play) struct CollectedExperience<T> {
    pub points: i32,
    pub delay: i32,
    pub collected: bool,
    pub after: Option<T>,
    pub messages: Vec<String>,
}

impl<T> Default for CollectedExperience<T> {
    fn default() -> Self {
        Self { points: 0, delay: 0, collected: false, after: None, messages: Vec::new() }
    }
}

pub(super) fn nearby(chunks: &Chunks, center: ChunkPos) -> impl Iterator<Item = ChunkPos> + '_ {
    (-1..=1)
        .flat_map(move |dz| (-1..=1).map(move |dx| ChunkPos::new(center.x + dx, center.z + dz)))
        .filter(|cell| chunks.contains_key(cell))
}

impl Ground {
    // Villager.rewardTradeXp constructs a single unsplit orb per purchase.
    // Stage them before committing the owner's stock and player's debit.
    pub(in crate::play::world) fn trade_orbs(
        &self,
        chunks: &Chunks,
        mut pos: [f64; 3],
        values: &[i32],
        source: [u8; 16],
        trigger: [u8; 16],
    ) -> io::Result<Vec<Orb>> {
        if values.is_empty() {
            return Ok(Vec::new());
        }
        pos[1] += 0.5;
        let mut rng = reward_random()?;
        let origin = OrbOrigin::VillagerTrade { source, trigger };
        values
            .iter()
            .map(|&value| {
                let orb = self.fresh_orb(chunks, value, pos, [0.; 3], origin, &mut rng)?;
                if !self.can_store(chunks, orb.chunk()) {
                    return Err(invalid("trade orb outside loaded region"));
                }
                Ok(orb)
            })
            .collect()
    }

    pub(in crate::play::world) fn publish_trade_orbs(&self, batch: Vec<Orb>) {
        self.publish_prepared_orbs(batch);
    }

    pub(in crate::play::world) fn publish_prepared_orbs(&self, batch: Vec<Orb>) {
        if batch.is_empty() {
            return;
        }
        let mut state = self.state.lock().unwrap();
        for orb in batch {
            state.add_orb(orb);
        }
    }

    pub(in crate::play::world) fn prepare_stand_experience(
        &self,
        chunks: &Chunks,
        pos: [f64; 3],
        experience: i32,
        source: [u8; 16],
    ) -> io::Result<Vec<Orb>> {
        if experience <= 0 {
            return Ok(Vec::new());
        }
        let mut rng = reward_random()?;
        let origin = OrbOrigin::EnvironmentalDeath(source);
        let settings = self.orb_rules();
        let mut batch = Vec::new();
        for value in split(experience, &settings) {
            if Orb::merge_award(&mut batch, pos, value, &settings, &mut rng) {
                continue;
            }
            let orb = self.fresh_orb(chunks, value, pos, [0.; 3], origin, &mut rng)?;
            if !self.can_store(chunks, orb.chunk()) {
                return Err(invalid("armor stand XP outside loaded region"));
            }
            batch.push(orb);
        }
        Ok(batch)
    }

    pub(in crate::play::world) fn award(
        &self,
        chunks: &Chunks,
        pos: [f64; 3],
        points: &[i32],
        origin: OrbOrigin,
    ) -> io::Result<()> {
        self.award_with_direction(chunks, pos, [0.; 3], points, origin)
    }

    pub(in crate::play::world) fn award_with_direction(
        &self,
        chunks: &Chunks,
        pos: [f64; 3],
        direction: [f64; 3],
        points: &[i32],
        origin: OrbOrigin,
    ) -> io::Result<()> {
        if points.is_empty() {
            return Ok(());
        }
        self.stage_awards(chunks, direction, std::iter::once((pos, points, origin)))
    }

    pub(in crate::play::world) fn award_many(
        &self,
        chunks: &Chunks,
        awards: &[([f64; 3], i32, OrbOrigin)],
    ) -> io::Result<()> {
        self.stage_awards(
            chunks,
            [0.; 3],
            awards
                .iter()
                .map(|(pos, amount, origin)| (*pos, std::slice::from_ref(amount), *origin)),
        )
    }

    // Animal.finalizeSpawnChildFromBreeding directly constructs one orb.
    // It bypasses denomination splitting and award-time merging, even with
    // fast orbs. Subsequent ticks still use the normal orb merge rules.
    pub(in crate::play::world) fn award_breeding(
        &self,
        chunks: &Chunks,
        awards: &[BreedingReward],
    ) -> io::Result<()> {
        if awards.is_empty() {
            return Ok(());
        }
        let mut rng = reward_random()?;
        let mut batch = Vec::with_capacity(awards.len());
        for award in awards.iter().filter(|a| a.value > 0) {
            let origin = OrbOrigin::Breed {
                source: award.child,
                trigger: award.breeder,
            };
            let orb = self.fresh_orb(chunks, award.value, award.pos, [0.; 3], origin, &mut rng)?;
            if !self.can_store(chunks, orb.chunk()) {
                return Err(invalid("orb outside loaded region"));
            }
            batch.push(orb);
        }
        let mut state = self.state.lock().unwrap();
        for orb in batch {
            state.add_orb(orb);
        }
        Ok(())
    }

    /// FishingHook.retrieve adds each catch with its own unsplit orb.
    pub(in crate::play::world) fn land_catch(
        &self,
        chunks: &Chunks,
        player: [f64; 3],
        hook: [u8; 16],
        angler: [u8; 16],
        mut catches: Vec<(GroundItem, i32)>,
    ) -> io::Result<()> {
        let [x, y, z] = player;
        let mut rng = reward_random()?;
        let mut orbs = Vec::new();
        for (drop, xp) in &mut catches {
            drop.reel_to(player);
            if *xp > 0 {
                let orb = self.fresh_orb(
                    chunks,
                    *xp,
                    [x, y + 0.5, z + 0.5],
                    [0.; 3],
                    OrbOrigin::Fishing {
                        source: hook,
                        trigger: angler,
                    },
                    &mut rng,
                )?;
                if !self.can_store(chunks, orb.chunk()) {
                    return Err(invalid("fishing reward outside loaded region"));
                }
                orbs.push(orb);
            }
        }
        let mut state = self.state.lock().unwrap();
        state.publish(catches.into_iter().map(|(drop, _)| drop).collect());
        for orb in orbs {
            state.add_orb(orb);
        }
        Ok(())
    }

    fn fresh_orb(
        &self,
        chunks: &Chunks,
        value: i32,
        pos: [f64; 3],
        direction: [f64; 3],
        origin: OrbOrigin,
        rng: &mut XoroshiroRandomSource,
    ) -> io::Result<Orb> {
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(|_| io::Error::other("orb UUID unavailable"))?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        let mut orb = Orb::spawn(self.id()?, uuid, value, pos, direction, rng)?.with_origin(origin);
        if self.copied.is_none() {
            // Only inspect the current owner's published terrain. Reuse a
            // column for adjacent shape queries, without keeping a read lock.
            let mut last: Option<(ChunkPos, Arc<ChunkData>)> = None;
            let registry = &self.registry;
            orb.unstuck_if_possible(|[x, y, z]| {
                let key = ChunkPos::new(x >> 4, z >> 4);
                if last.as_ref().is_none_or(|(at, _)| *at != key) {
                    let loaded = chunks.get(&key).filter(|c| c.editable && !c.copied)?;
                    last = Some((key, loaded.chunk.read().ok()?.clone()));
                }
                let state = last.as_ref()?.1.block(x, y, z)?;
                let meta = registry.block_metadata(registry.block_id(state)?)?;
                (!meta.dynamic_shape).then_some(meta.collision.as_ref())
            });
        }
        Ok(orb)
    }

    fn stage_awards<'a>(
        &self,
        chunks: &Chunks,
        direction: [f64; 3],
        awards: impl Iterator<Item = ([f64; 3], &'a [i32], OrbOrigin)> + Clone,
    ) -> io::Result<()> {
        let pose = |pos| crate::auxiliary::EntityPose {
            pos,
            ..Default::default()
        };
        let mut cells = HashSet::new();
        for (pos, _, _) in awards.clone() {
            let pose = pose(pos);
            pose.validate()?;
            let center = pose.chunk();
            if !self.can_store(chunks, center) {
                return Err(invalid("orb outside loaded region"));
            }
            cells.extend(nearby(chunks, center));
        }
        if cells.is_empty() {
            return Ok(());
        }
        // Capture each loaded list once, then release the index lock before
        // cloning orbs, drawing randomness or running merge checks.
        let snapshots = {
            let state = self.state.lock().unwrap();
            cells
                .into_iter()
                .filter_map(|cell| state.orbs.get(&cell).map(|list| (cell, list.clone())))
                .collect::<Vec<_>>()
        };
        let mut changed: HashMap<_, _> = snapshots
            .into_iter()
            .map(|(cell, list)| (cell, list.as_ref().clone()))
            .collect();
        let settings = &self.orb_rules();
        let seed = getrandom::u64().map_err(|_| io::Error::other("orb randomness unavailable"))?;
        let mut rng = XoroshiroRandomSource::new(seed as i64);
        let mut transitions = Vec::new();
        let mut all = Vec::<Orb>::new();
        for (pos, points, origin) in awards {
            let center = pose(pos).chunk();
            // Reassemble the window even at the same center. Newly spawned
            // orbs must rejoin their chunk before scanning the next death.
            for orb in all.drain(..) {
                changed.entry(orb.chunk()).or_default().push(orb);
            }
            for cell in nearby(chunks, center) {
                if let Some(list) = changed.get_mut(&cell) {
                    all.append(list);
                }
            }
            for value in points.iter().flat_map(|&amount| split(amount, settings)) {
                if Orb::merge_award(&mut all, pos, value, settings, &mut rng) {
                    continue;
                }
                // Merging uses the impact point. Only a new entity receives
                // the directional offset, which can cross a chunk seam.
                let orb = self.fresh_orb(chunks, value, pos, direction, origin, &mut rng)?;
                if !self.can_store(chunks, orb.chunk()) {
                    return Err(invalid("orb outside loaded region"));
                }
                transitions.push((orb.id(), Some(orb.chunk())));
                all.push(orb);
            }
        }
        self.publish_orbs(changed, all, transitions, None);
        Ok(())
    }

    fn publish_orbs(
        &self,
        mut changed: HashMap<ChunkPos, Vec<Orb>>,
        all: Vec<Orb>,
        transitions: Vec<(i32, Option<ChunkPos>)>,
        travel: Option<(&mobs::Simulation, Vec<mobs::portal::Departure>)>,
    ) {
        let sources = changed.keys().copied().collect::<Vec<_>>();
        for orb in all {
            if !orb.is_removed() {
                changed.entry(orb.chunk()).or_default().push(orb);
            }
        }
        let mut state = self.state.lock().unwrap();
        for (id, destination) in transitions {
            if let Some(pos) = destination {
                state.slices.enter(id, pos);
            } else {
                state.slices.remove(id);
            }
        }
        mobs::publish_groups(&mut state.orbs, sources.into_iter(), changed);
        if let Some((sim, departures)) = travel {
            state.detach_ground(sim, departures);
        }
    }
}

impl WorldAccess {
    pub fn plugin_award_block_experience(&self, pos: [i32; 3], amount: i32) -> Result<(), PluginBlockError> {
        use PluginBlockError::Unavailable;
        if amount <= 0 {
            return Ok(());
        }
        let pose = EntityPose { pos: pos.map(|value| f64::from(value) + 0.5), ..Default::default() };
        let store = self.plugin_spawn_store(pose)?;
        let chunks = store.try_lock().map_err(|_| Unavailable)?;
        Self::validate_plugin_spawn_column(&chunks, pose.chunk())?;
        let ground = self.ground.upgrade().ok_or(Unavailable)?;
        ground.get().ok_or(Unavailable)?
            .award(&chunks, pose.pos, &[amount], OrbOrigin::BlockBreak(None)).map_err(|_| Unavailable)
    }
}

impl World {
    pub(in crate::play) fn award_experience(
        &self,
        view: &View,
        pos: [f64; 3],
        points: Vec<i32>,
        origin: OrbOrigin,
    ) -> io::Result<()> {
        if points.is_empty() {
            return Ok(());
        }
        let ground = self.ground.clone();
        self.call(view.center, move |chunks| {
            ground.get().unwrap().award(chunks, pos, &points, origin)
        })?
    }
}

impl Ground {
    pub(super) fn tick_orbs(
        &self,
        chunks: &Chunks,
        live: &TickWorld,
        fluids: Option<&Fluids>,
        climate: Option<&mobs::Simulation>,
        lids: &crate::drops::motion::Lids,
    ) -> io::Result<()> {
        let (entries, players) = {
            let mut state = self.state.lock().unwrap();
            state.restore_transfers(chunks, live);
            let entries = chunks.entity_groups(live, &state.orbs);
            if entries.is_empty() {
                return Ok(());
            }
            (
                entries,
                state.collectors.values().copied().collect::<Vec<_>>(),
            )
        };
        let settings = &self.orb_rules();
        let mut changed = HashMap::new();
        let mut all = Vec::new();
        for (cell, list) in entries {
            changed.insert(cell, Vec::new());
            all.extend(list.iter().cloned());
        }
        all.sort_unstable_by_key(Orb::id);
        // Avoid a quadratic scan across groups whose value or group id
        // already disqualifies them. Region entity IDs are positive.
        let mut groups = HashMap::<(i32, i32), Vec<usize>>::new();
        let key = |orb: &Orb| {
            if settings.fast_orbs {
                (0, 0)
            } else {
                (orb.value(), orb.id() % settings.groups_per_area.max(1))
            }
        };
        if all.iter().any(|o| o.merge_due(settings)) {
            for (i, orb) in all.iter().enumerate() {
                groups.entry(key(orb)).or_default().push(i);
            }
        }
        // Acquire the neighboring biome snapshots only for a burning orb
        // during rain. Reuse them on this owner until publication.
        let mut terrain = HashMap::new();
        let rain = std::cell::OnceCell::new();
        let mut transitions = Vec::new();
        let mut departures = Vec::new();
        for i in 0..all.len() {
            let (before, rest) = all.split_at_mut(i);
            let (orb, after) = rest.split_first_mut().unwrap();
            if orb.is_removed() {
                continue;
            }
            if climate.is_some_and(|sim| sim.above_ceiling(orb.pos()[1])) {
                orb.discard();
                transitions.push((orb.id(), None));
                continue;
            }
            if orb.merge_due(settings) {
                for &j in &groups[&key(orb)] {
                    let other = match j.cmp(&i) {
                        std::cmp::Ordering::Less => &mut before[j],
                        std::cmp::Ordering::Greater => &mut after[j - i - 1],
                        std::cmp::Ordering::Equal => continue,
                    };
                    if orb.try_merge_with(other, settings, |target, source| {
                        self.orb_merge_events.as_ref().is_none_or(|permit| {
                            permit(crate::play::paper_events::OrbMerge {
                                world: self.dimension,
                                target,
                                source,
                                chunks: [target.chunk(), source.chunk()]
                                    .map(|pos| chunks[&pos].chunk.read().unwrap().clone()),
                            })
                        })
                    }) {
                        transitions.push((other.id(), None));
                    }
                }
            }
            let old = orb.clone();
            orb.tick_with_lids(
                settings,
                &self.registry,
                &players,
                fluids,
                |x, y, z| self.block(chunks, x, y, z),
                lids,
                |actor, column| {
                    let Some(sim) = climate else { return Ok(true) };
                    farming::bubble::inside(sim, chunks, column, || {
                        crate::play::PlateEntity::Orb(Box::new(actor.clone()))
                    })
                },
            )?;
            if !self.can_store(chunks, orb.chunk()) {
                *orb = old;
            } else {
                if orb.burning()
                    && !orb.is_removed()
                    && let Some(sim) = climate
                    && *rain.get_or_init(|| sim.clock.climate().1.is_raining())
                {
                    for pos in nearby(chunks, orb.chunk()) {
                        terrain.entry(pos).or_insert_with(|| {
                            chunks.get(&pos).unwrap().chunk.read().unwrap().clone()
                        });
                    }
                    let [x, y, z] = orb.pos().map(|v| v.floor() as i32);
                    let top = orb.bounds().max[1].floor() as i32;
                    if sim.raining_at(&terrain, [x, y, z])
                        || (y != top && sim.raining_at(&terrain, [x, top, z]))
                    {
                        orb.extinguish();
                    }
                }
                if slices::moved(old.pos(), orb.pos()) {
                    transitions.push((orb.id(), Some(orb.chunk())));
                }
                if orb.is_removed() {
                    transitions.push((orb.id(), None));
                } else if self.copied.is_none()
                    && let Some(sim) = climate
                    && let Some(request) = sim.orb_portal(orb, old.pos(), chunks)
                {
                    departures.push(request);
                }
            }
        }
        self.publish_orbs(
            changed,
            all,
            transitions,
            climate.map(|sim| (sim, departures)),
        );
        Ok(())
    }

    // Player.aiStep chooses one random touching orb each tick.
    fn collect_orb<T>(
        &self,
        chunks: &Chunks,
        center: ChunkPos,
        player: i32,
        area: PickupArea,
        controls: Option<&PlayerControls>,
        finish: impl FnOnce(&mut Orb, i32, &mut Vec<String>, &RegistrySnapshot) -> io::Result<(i32, T)>,
        claim: &Claim<CollectedExperience<T>>,
    ) -> io::Result<()> {
        use crate::random::RandomSource;
        let mut result = CollectedExperience::default();
        let lists = {
            let state = self.state.lock().unwrap();
            grid(center)
                .filter(|p| chunks.contains_key(p))
                .filter_map(|cell| state.orbs.get(&cell).cloned())
                .collect::<Vec<_>>()
        };
        let touching = lists
            .iter()
            .flat_map(|list| list.iter())
            .filter(|orb| orb.touches_area(area))
            .collect::<Vec<_>>();
        if touching.is_empty() {
            return claim.respond(result);
        }
        let seed =
            getrandom::u64().map_err(|_| io::Error::other("XP pickup randomness unavailable"))?;
        let mut rng = XoroshiroRandomSource::new(seed as i64);
        let candidate = touching[rng.next_bounded(touching.len() as i32) as usize].clone();
        let cell = candidate.chunk();
        drop(lists);
        let mut orb = candidate.clone();
        let mut cancelled = false;
        let mut cooldown = if self.orb_rules().fast_orbs { 0 } else { 2 };
        if let Some(listener) = controls {
            let reply = listener(
                player,
                PlayerControl::PickupExperience {
                    orb: Box::new(candidate.clone()),
                    cooldown,
                },
            );
            result.messages = reply.messages;
            cancelled = reply.cancelled;
            cooldown = reply.experience.unwrap_or(cooldown).max(0);
            if let Some(reward) = reply.orb_reward {
                orb.set_reward(reward);
            }
        }
        if !cancelled {
            let (points, after) = finish(&mut orb, cooldown, &mut result.messages, &self.registry)?;
            result.points = points;
            result.delay = cooldown;
            result.collected = true;
            result.after = Some(after);
            orb.collect_unit();
        }
        claim.commit(|| {
            let mut state = self.state.lock().unwrap();
            let Some((list, index)) = state.orbs.get_mut(&cell).and_then(|list| {
                let index = list.iter().position(|orb| orb == &candidate)?;
                Some((list, index))
            }) else {
                return Ok(CollectedExperience { messages: result.messages, ..Default::default() });
            };
            let list = Arc::make_mut(list);
            let id = orb.id();
            if orb.is_removed() {
                list.remove(index);
                if list.is_empty() {
                    state.orbs.remove(&cell);
                }
                state.slices.remove(id);
            } else {
                list[index] = orb;
            }
            if result.collected {
                state.take(id, player, 1);
            }
            Ok(result)
        })
    }
}

/// Bound to the tracking connection. Disconnects remove the player's
/// attraction target without requiring a separate world callback.
pub(in crate::play) struct CollectorGuard {
    ground: Weak<std::sync::OnceLock<Ground>>,
    id: i32,
    pos: Option<[f64; 3]>,
}

impl CollectorGuard {
    pub(in crate::play) fn update(&mut self, pos: Option<[f64; 3]>) {
        if self.pos == pos {
            return;
        }
        self.pos = pos;
        if let Some(store) = self.ground.upgrade()
            && let Some(ground) = store.get()
        {
            let mut state = ground.state.lock().unwrap();
            if let Some(pos) = pos {
                state.collectors.insert(
                    self.id,
                    Collector {
                        id: self.id,
                        pos,
                        eye_height: 1.62f32.into(),
                    },
                );
            } else {
                state.collectors.remove(&self.id);
            }
        }
    }
}

impl Drop for CollectorGuard {
    fn drop(&mut self) {
        self.update(None);
    }
}

impl World {
    pub(in crate::play) fn collector(&self, id: i32) -> CollectorGuard {
        CollectorGuard {
            ground: Arc::downgrade(&self.ground),
            id,
            pos: None,
        }
    }
    #[cfg(test)]
    pub(in crate::play) fn pick_up_experience(
        &self,
        view: &View,
        slot: &roster::Slot,
        area: PickupArea,
        controls: Option<&PlayerControls>,
    ) -> io::Result<CollectedExperience<()>> {
        self.collect_experience(view, slot, area, controls, |orb, _, _, _| Ok((orb.value(), ())))
    }

    pub(in crate::play) fn collect_experience<T: Send + 'static>(
        &self,
        view: &View,
        slot: &roster::Slot,
        area: PickupArea,
        controls: Option<&PlayerControls>,
        finish: impl FnOnce(&mut Orb, i32, &mut Vec<String>, &RegistrySnapshot) -> io::Result<(i32, T)> + Send + 'static,
    ) -> io::Result<CollectedExperience<T>> {
        let id = slot.id;
        let center = view.center;
        let controls = controls.cloned();
        self.ground_call(view, Some(slot), move |ground, chunks, claim| {
            ground.collect_orb(chunks, center, id, area, controls.as_ref(), finish, claim)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::VANILLA_SNAPSHOT;

    #[test]
    fn ticking_orb_merge_veto_preserves_both_orbs_in_normal_and_fast_modes() -> io::Result<()> {
        for fast_orbs in [false, true] {
            let dir = tempfile::tempdir()?;
            let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
            let allowed = Arc::new(AtomicBool::new(false));
            let (send, receive) = std::sync::mpsc::channel();
            let play = PlaySettings {
                paper_events: crate::play::PaperEvents {
                    orb_merge: Some(Arc::new({
                        let allowed = allowed.clone();
                        move |event| {
                            let (target, source) = (event.target, event.source);
                            send.send((target.id(), source.id(), target.value(), source.value(),
                                target.count(), source.count(), target.age(), source.age())).unwrap();
                            allowed.load(Ordering::Relaxed)
                        }
                    })),
                    ..Default::default()
                },
                ..Default::default()
            };
            let (world, executor) = World::configured(dir.path(), &play)?;
            world.install_ground(dir.path(), registry, Default::default(), OrbSettings {
                groups_per_area: 1,
                fast_orbs,
                ..Default::default()
            })?;
            let (_view, _) = world.watch(CENTER)?;
            world.live.control(CENTER).unwrap().post(crate::tick::Action::Pause).unwrap();
            let ground = world.ground.clone();
            let live = world.live.clone();
            world.call(CENTER, move |chunks| -> io::Result<()> {
                let ground = ground.get().unwrap();
                let target_value = 5;
                let source_value = if fast_orbs { 7 } else { 5 };
                let make_orbs = || -> io::Result<_> {
                    let mut orbs = ground.trade_orbs(
                        chunks, [40.5, 68., 40.5], &[target_value, source_value], [1; 16], [2; 16],
                    )?;
                    for (orb, age) in orbs.iter_mut().zip([12, 4]) {
                        let mut fields = orb.to_nbt()?;
                        fields.insert("Age", Tag::Short(age));
                        fields.insert("Motion", Tag::List(vec![Tag::Double(0); 3]));
                        *orb = Orb::from_nbt(orb.id(), &fields)?;
                    }
                    Ok(orbs)
                };
                let tick = || ground.tick_orbs(chunks, &live, None, None, &Default::default());
                for accept in [false, true] {
                    allowed.store(accept, Ordering::Relaxed);
                    let orbs = make_orbs()?;
                    let (target, source) = (orbs[0].id(), orbs[1].id());
                    // Reset the owner batch so both attempts begin at the same merge opportunity.
                    {
                        let mut state = ground.state.lock().unwrap();
                        if let Some(old) = state.orbs.remove(&CENTER) {
                            for orb in old.iter() {
                                state.slices.remove(orb.id());
                            }
                        }
                    }
                    ground.publish_prepared_orbs(orbs);
                    if fast_orbs {
                        tick()?;
                    }
                    tick()?;
                    let calls = receive.try_iter().collect::<Vec<_>>();
                    let age_tick = i32::from(fast_orbs);
                    assert_eq!(calls.first(), Some(&(target, source, target_value, source_value,
                        1, 1, 12 + age_tick, 4 + age_tick)));
                    let snapshot = ground.snapshot(CENTER, 0);
                    let survivor = &snapshot.orbs[&target];
                    if accept {
                        assert_eq!(snapshot.orbs.len(), 1);
                        assert_eq!(survivor.count(), if fast_orbs { 1 } else { 2 });
                        assert_eq!(survivor.value(), if fast_orbs { 12 } else { 5 });
                        assert_eq!(survivor.age(), 5 + age_tick);
                    } else {
                        assert_eq!(snapshot.orbs.len(), 2);
                        assert_eq!((survivor.value(), survivor.count(), survivor.age()),
                            (target_value, 1, 13 + age_tick));
                        let other = &snapshot.orbs[&source];
                        assert_eq!((other.value(), other.count(), other.age()),
                            (source_value, 1, 5 + age_tick));
                    }
                }
                Ok(())
            })??;
            executor.shutdown().unwrap();
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn unstuck_orb_awards_move_only_fresh_entities_and_merge_once() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let settings = OrbSettings {
            groups_per_area: 1,
            ..Default::default()
        };
        world.install_ground(dir.path(), registry, Default::default(), settings)?;
        let (_view, _) = world.watch(CENTER)?;
        let ground = world.ground.clone();
        let orbs = world.call(CENTER, move |chunks| -> io::Result<_> {
            let ground = ground.get().unwrap();
            let reason = OrbOrigin::ExperienceBottle {
                source: [2; 16],
                trigger: None,
            };
            // The initial up offset leaves the orb partly inside flat grass.
            ground.award_with_direction(
                chunks,
                [40.5, 63.625, 40.5],
                [0., 1., 0.],
                &[3, 3],
                reason,
            )?;
            ground.award(
                chunks,
                [42.5, 63.875, 40.5],
                &[1],
                OrbOrigin::BlockBreak(None),
            )?;
            Ok(ground
                .snapshot(CENTER, 0)
                .orbs
                .into_values()
                .collect::<Vec<_>>())
        })??;
        executor.shutdown().unwrap();
        assert_eq!(orbs.len(), 2);
        assert_eq!(
            (orbs[0].pos(), orbs[0].value(), orbs[0].count()),
            ([40.5, 64., 40.5], 3, 2)
        );
        assert_eq!(
            (orbs[1].pos(), orbs[1].value(), orbs[1].count()),
            ([42.5, 64., 40.5], 1, 1)
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn breeding_orbs_start_whole_and_keep_the_child_and_optional_breeder() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
        let (world, executor) = World::open(dir.path(), TickRate::default())?;
        let settings = OrbSettings {
            groups_per_area: 1,
            ..Default::default()
        };
        world.install_ground(dir.path(), registry, Default::default(), settings)?;
        let (_view, _) = world.watch(CENTER)?;
        let ground = world.ground.clone();
        let reward = BreedingReward {
            pos: [40.5, 64., 40.5],
            value: 5,
            child: [1; 16],
            breeder: Some([2; 16]),
        };
        let mut orbs = world.call(CENTER, move |chunks| -> io::Result<Vec<Orb>> {
            let ground = ground.get().unwrap();
            let outside = BreedingReward {
                pos: [400., 64., 400.],
                ..reward
            };
            if ground.award_breeding(chunks, &[reward, outside]).is_ok() {
                return Err(invalid("accepted award outside the active owner"));
            }
            ground.award_breeding(
                chunks,
                &[
                    reward,
                    BreedingReward {
                        child: [3; 16],
                        breeder: None,
                        ..reward
                    },
                    BreedingReward { value: 0, ..reward },
                ],
            )?;
            Ok(ground.snapshot(CENTER, 0).orbs.into_values().collect())
        })??;
        executor.shutdown().unwrap();
        assert_eq!(orbs.len(), 2);
        for (orb, source) in orbs.iter().zip([1, 3]) {
            assert_eq!((orb.pos(), orb.value(), orb.count()), (reward.pos, 5, 1));
            let saved = orb.to_nbt()?;
            let Some(Tag::Compound(data)) = saved.get("Paper.ExpData") else {
                panic!()
            };
            assert_eq!(data.get("reason"), Some(&Tag::String("BREED".into())));
            let uuid = |byte| Tag::IntArray(vec![i32::from_be_bytes([byte; 4]); 4]);
            assert_eq!(data.get("source"), Some(&uuid(source)));
            assert_eq!(data.get("trigger"), (source == 1).then(|| uuid(2)).as_ref());
            assert_eq!(
                Orb::from_nbt(orb.id(), &saved)?
                    .to_nbt()?
                    .get("Paper.ExpData"),
                saved.get("Paper.ExpData")
            );
        }
        let [first, second] = &mut orbs[..] else {
            unreachable!()
        };
        assert!(first.merge_due(&settings) && first.try_merge(second, &settings));
        assert_eq!((first.value(), first.count()), (5, 2));
        Ok(())
    }

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn owner_awards_collection_history_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
        let open = || {
            let (world, executor) = World::open(dir.path(), TickRate::default()).unwrap();
            world
                .install_ground(
                    dir.path(),
                    registry.clone(),
                    DropSettings::default(),
                    OrbSettings {
                        fast_orbs: true,
                        ..Default::default()
                    },
                )
                .unwrap();
            (world, executor)
        };
        let (world, executor) = open();
        let (view, _) = world.watch(CENTER).unwrap();
        let mut collector = world.collector(7);
        let pos = [40.5, 64., 40.5];
        collector.update(Some(pos));
        let player = [5; 16];
        let origin = OrbOrigin::Furnace(Some(player));
        let ground = world.ground.clone();
        let probe = ground.clone();
        let veto: PlayerControls = Arc::new(move |player, event| {
            assert_eq!(player, 7);
            let PlayerControl::PickupExperience { orb, cooldown } = event else {
                panic!("expected an XP pickup")
            };
            assert_eq!((orb.value(), cooldown), (10, 0));
            // A plugin may inspect the world during the pickup event.
            let current = probe.get().unwrap().snapshot(CENTER, 0);
            assert_eq!(current.orbs.get(&orb.id()), Some(orb.as_ref()));
            ControlReply {
                cancelled: true,
                experience: Some(6),
                messages: vec!["denied".into()],
                ..Default::default()
            }
        });
        let (before, points, delay) = world
            .call(CENTER, move |chunks| {
                let ground = ground.get().unwrap();
                ground.award(chunks, pos, &[4, 8], origin).unwrap();
                let before = ground.snapshot(CENTER, 0);
                let area = PickupArea::new(crate::registry::CollisionBox::standing(pos));
                let collect = |controls| {
                    let claim = Claim::new(None);
                    let status = ground.collect_orb(chunks, CENTER, 7, area, controls, |orb, _, _, _| Ok((orb.value(), ())), &claim);
                    claim.finish(status).unwrap()
                };
                let rejected = collect(Some(&veto));
                assert_eq!((rejected.points, rejected.delay), (0, 0));
                assert_eq!(rejected.messages, ["denied"]);
                assert!(!rejected.collected);
                let unchanged = ground.snapshot(CENTER, 0);
                assert_eq!(unchanged.orbs, before.orbs);
                assert_eq!(unchanged.sequence, before.sequence);
                let collected = collect(None);
                (before, collected.points, collected.delay)
            })
            .unwrap();
        // Each recipe contributes its own denomination in fast mode.
        assert_eq!((points, delay), (10, 0));
        assert_eq!(before.orbs.len(), 1);
        let orb = before.orbs.values().next().unwrap();
        let saved = orb.to_nbt().unwrap();
        let Some(Tag::Compound(paper)) = saved.get("Paper.ExpData") else {
            panic!("no award origin")
        };
        assert_eq!(paper.get("reason"), Some(&Tag::String("FURNACE".into())));
        assert_eq!(
            paper.get("trigger"),
            Some(&Tag::IntArray(vec![i32::from_be_bytes([5; 4]); 4]))
        );
        let after = world.drops(CENTER, 0);
        assert!(after.orbs.is_empty());
        assert_eq!(after.collected, [(orb.id(), 7, 1)]);
        assert!(world.drops(CENTER, after.sequence).collected.is_empty());

        world
            .award_experience(&view, pos, vec![17], OrbOrigin::PlayerDeath(player))
            .unwrap();
        world
            .drop_stacks(
                &view,
                None,
                Source::Block([40, 64, 40]),
                vec![Item::new("stone", 8).unwrap()],
            )
            .unwrap();
        let snapshot = world.drops(CENTER, 0);
        assert_eq!(snapshot.items.len(), 1);
        let orb = snapshot.orbs.values().next().unwrap();
        assert_eq!(orb.following(), Some(7));
        assert_ne!(orb.id(), snapshot.items.values().next().unwrap().id());
        drop(collector);
        assert!(
            world
                .ground
                .get()
                .unwrap()
                .state
                .lock()
                .unwrap()
                .collectors
                .is_empty()
        );
        drop(view);
        executor.shutdown().unwrap();
        world.save_ground().unwrap();
        drop(world);

        let (world, executor) = open();
        let saved = world.drops(CENTER, 0);
        assert_eq!(saved.items.len(), 1);
        assert_eq!(saved.orbs.len(), 1);
        let restored = saved.orbs.values().next().unwrap();
        assert_eq!(restored.uuid(), orb.uuid());
        assert_eq!(restored.value(), 17);
        assert_eq!(restored.following(), None);
        let saved = restored.to_nbt().unwrap();
        let Some(Tag::Compound(paper)) = saved.get("Paper.ExpData") else {
            panic!("no death origin")
        };
        assert_eq!(
            paper.get("reason"),
            Some(&Tag::String("PLAYER_DEATH".into()))
        );
        assert_eq!(
            paper.get("source"),
            Some(&Tag::IntArray(vec![i32::from_be_bytes([5; 4]); 4]))
        );
        executor.shutdown().unwrap();
    }
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn ground_seam_arrivals_append_and_then_sleep() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    world.install_ground(dir.path(), registry, Default::default(), Default::default())?;
    let west = ChunkPos::new(0, 0);
    let east = ChunkPos::new(1, 0);
    let (_view, _) = world.watch(west)?;
    let live = world.live.clone();
    let items = world.ground.clone();
    world.call(west, move |chunks| -> io::Result<()> {
        let ground = items.get().unwrap();
        for x in [15.95, 24.] {
            let pos = [x, 70., 8.];
            let motion = [0.4, 0., 0.];
            let mut item = ground.spawn(Source::Mob(pos), Item::new("minecraft:stone", 1)?)?;
            item.dispensed(motion);
            let id = ground.id()?;
            let orb = Orb::new(id, (id as i128).to_be_bytes(), 2, pos, motion)?;
            let mut state = ground.state.lock().unwrap();
            state.add_item(item);
            state.add_orb(orb);
        }
        // A direct call uses the all-visible fallback for the key list.
        ground.tick(chunks, &live, None, None)?;
        let (drops, orbs) = {
            let state = ground.state.lock().unwrap();
            assert!(!state.items.contains_key(&west) && !state.orbs.contains_key(&west));
            (state.items[&east].clone(), state.orbs[&east].clone())
        };
        assert_eq!(
            drops.iter().map(GroundItem::age).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(orbs.iter().map(Orb::age).collect::<Vec<_>>(), [0, 1]);
        ground.tick(chunks, &live, None, None)?;
        let state = ground.state.lock().unwrap();
        assert!(Arc::ptr_eq(&drops, &state.items[&east]));
        assert!(Arc::ptr_eq(&orbs, &state.orbs[&east]));
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[cfg(test)]
#[test]
fn pickup_uses_the_edited_value_and_decrements_the_final_count() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (world, executor) = World::open(root.path(), TickRate::default())?;
    world.install_ground(root.path(), registry, DropSettings::default(), OrbSettings::default())?;
    let center = ChunkPos::new(2, 2);
    let (_view, _) = world.watch(center)?;
    let ground = world.ground.clone();
    world.call(center, move |chunks| -> io::Result<()> {
        let ground = ground.get().unwrap();
        let pos = [40.5, 64., 40.5];
        ground.award(chunks, pos, &[7], OrbOrigin::Furnace(None))?;
        let listener: PlayerControls = Arc::new(|_, event| {
            let PlayerControl::PickupExperience { orb, .. } = event else { panic!("expected orb pickup") };
            assert_eq!((orb.value(), orb.count()), (7, 1));
            ControlReply { experience: Some(4), orb_reward: Some((12, 3)), ..Default::default() }
        });
        let claim = Claim::new(None);
        let status = ground.collect_orb(
            chunks, center, 42, PickupArea::new(crate::registry::CollisionBox::standing(pos)), Some(&listener),
            |orb, delay, _, _| {
                assert_eq!((orb.value(), orb.count(), delay), (12, 3, 4));
                orb.set_reward((21, 5));
                Ok((12, ()))
            },
            &claim,
        );
        let result = claim.finish(status)?;
        assert_eq!((result.points, result.delay), (12, 4));
        let after = ground.snapshot(center, 0);
        let orb = after.orbs.values().next().unwrap();
        assert_eq!((orb.value(), orb.count()), (21, 4));
        assert_eq!(after.collected, [(orb.id(), 42, 1)]);
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}
