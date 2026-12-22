//! Falling entities in their current chunk. The scheduler owns
//! movement and block changes; readers see an immutable group per chunk.
use super::*;
use crate::play::EntityChangeSource;
use crate::player_data::Item;

mod motion;
mod saved;

pub(super) type Groups = HashMap<ChunkPos, Arc<Vec<Falling>>>;

#[derive(Clone, Debug)]
pub(in crate::play) struct Falling {
    pub id: i32,
    pub uuid: [u8; 16],
    pub pose: EntityPose,
    pub state: BlockState,
    pub start: [i32; 3],
    pub ticks: i32,
    pub precise: bool,
    // Each tracker that paired this entity can consume its last block
    // transition once, even after removal from the live entity table.
    pub landing: Arc<std::sync::OnceLock<([i32; 3], u32)>>,
    pub(super) portal_cooldown: i32,
    pub distance: f64,
    pub hurt: f32,
    pub(super) hurt_entities: bool,
    pub(super) hurt_max: i32,
    pub(super) drop_item: bool,
    pub(super) cancel_drop: bool,
    pub(super) tile: Option<Arc<crate::nbt::Compound>>,
}

#[cfg(test)]
fn anvil_damage(distance: f64) -> Option<f32> {
    (distance > 1.).then(|| (2. * (distance - 1.)).min(40.) as f32)
}

fn anvil_wear(state: &BlockState, roll: f32) -> Option<BlockState> {
    if roll < 0.12 {
        crate::anvil::damaged(state)
    } else {
        None
    }
}

impl Falling {
    pub(super) fn contact_actor(
        &self,
        registry: &RegistrySnapshot,
    ) -> Option<crate::play::PlateEntity> {
        Some(crate::play::PlateEntity::Falling {
            id: self.id,
            uuid: self.uuid,
            pose: self.pose,
            state: registry.block_id(&self.state)?,
            start: self.start,
            ticks: self.ticks,
        })
    }

    fn block_pos(&self) -> [i32; 3] {
        self.pose.pos.map(|v| v.floor() as i32)
    }

    pub(in crate::play::world) fn approved(
        &self,
        sim: &Simulation,
        chunk: &Arc<ChunkData>,
        pos: [i32; 3],
        old: &BlockState,
        new: &BlockState,
    ) -> bool {
        let Some(handler) = &sim.entity_change_block_events else {
            return true;
        };
        let Some(owner) = sim.owner.upgrade() else {
            return false;
        };
        if !owner.owns(self.pose.chunk()) {
            return false;
        }
        handler(EntityChangeBlockEvent {
            source: EntityChangeSource::Falling {
                id: self.id,
                uuid: self.uuid,
                pose: self.pose,
                state: self.state.clone(),
                start: self.start,
                ticks: self.ticks,
            },
            default_cancelled: false,
            pos,
            old: old.clone(),
            new: new.clone(),
            chunk: chunk.clone(),
            owner,
        })
    }

    // A landing veto discards the entity without falling back to an item.
    fn land(
        &mut self,
        sim: &Simulation,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        water: Option<[i32; 3]>,
    ) -> io::Result<bool> {
        let pos @ [x, y, z] = water.unwrap_or_else(|| self.block_pos());
        let key = ChunkPos::new(x >> 4, z >> 4);
        let loaded = chunks.get_mut(&key).unwrap();
        let snapshot = loaded.chunk.read().unwrap().clone();
        let Some(old) = snapshot.block(x, y, z) else {
            return Ok(false);
        };
        let Some(meta) = sim.registry.chunk_metadata(old) else {
            return Ok(false);
        };
        if !meta.replaceable
            || meta.has_block_entity
            || !snapshot.bed_space(pos)
            || water.is_none()
                && snapshot.block(x, y - 1, z).is_none_or(|below| {
                    sim.registry.chunk_metadata(below).is_none()
                        || farming::gravity::free(&sim.registry, below)
                })
            || (*self.state.name() == farming::pointed::ID
                && !farming::pointed::survives(&sim.registry, &snapshot, pos, &self.state))
        {
            return Ok(false);
        }
        if self.state.property("waterlogged").is_some()
            && sim
                .registry
                .fluid_state(meta.fluid_state)
                .is_some_and(|fluid| fluid.name == "minecraft:water")
        {
            self.state = self.state.clone().with_property("waterlogged", "true");
        }
        if !self.approved(sim, &snapshot, pos, old, &self.state) {
            return Ok(true);
        }
        let old = {
            let mut current = loaded.chunk.write().unwrap();
            if loaded.writing.strong_count() != 0 || !Arc::ptr_eq(&current, &snapshot) {
                return Ok(false);
            }
            let mut staged = (*snapshot).clone();
            let old = staged
                .set_block(x, y, z, self.state.clone())
                .map_err(io::Error::other)?;
            if sim
                .registry
                .chunk_metadata(&self.state)
                .is_some_and(|m| m.has_block_entity)
            {
                let Some(data) = self.tile_record(&sim.registry) else {
                    return Ok(false);
                };
                if staged.install_template_record(pos, data).is_err() {
                    return Ok(false);
                }
            }
            *current = Arc::new(staged);
            old
        };
        sim.dirty.mark(key, loaded);
        loaded.publish(pos, &old, &self.state);
        if farming::gravity::powder(&self.state) {
            let current = loaded.chunk.read().unwrap().clone();
            let formed =
                farming::gravity::placement(sim, chunks, &current, pos, &old, self.state.clone());
            if formed != self.state {
                let loaded = chunks.get_mut(&key).unwrap();
                {
                    let mut data = loaded.chunk.write().unwrap();
                    if !Arc::ptr_eq(&data, &current) || loaded.writing.strong_count() != 0 {
                        return Ok(true);
                    }
                    drop(current);
                    Arc::make_mut(&mut data)
                        .set_block(x, y, z, formed.clone())
                        .map_err(io::Error::other)?;
                }
                sim.dirty.mark(key, loaded);
                loaded.publish(pos, &self.state, &formed);
            }
        }
        if let Some(circuit) = sim.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.notify(chunks, ground, pos, sim.registry.block_id(&old))?;
        }
        if let Some(flow) = flow {
            flow.notify(chunks, ground, pos)?;
        }
        if let Some(id) = chunks.get(&key).and_then(|loaded| {
            sim.registry
                .block_id(loaded.chunk.read().unwrap().block(x, y, z)?)
        }) {
            let _ = self.landing.set((pos, id));
        }
        Ok(true)
    }
}

impl WorldAccess {
    pub(crate) fn plugin_falling_block(
        &self,
        pos: [f64; 3],
        state: BlockState,
    ) -> Result<[u8; 16], PluginBlockError> {
        use PluginBlockError::Unavailable;
        let pose = EntityPose { pos, ..Default::default() };
        let store = self.plugin_spawn_store(pose)?;
        let owner = self.mobs.upgrade().ok_or(Unavailable)?;
        let sim = owner.get().ok_or(Unavailable)?;
        let chunks = store.try_lock().map_err(|_| Unavailable)?;
        Self::validate_plugin_spawn_column(&chunks, pose.chunk())?;
        if sim.registry.is_air(&state) || sim.registry.block_id(&state).is_none() {
            return Err(Unavailable);
        }
        let mut fall = sim.falling(pos.map(|v| v.floor() as i32), state, 0.)
            .map_err(|_| Unavailable)?;
        fall.pose = pose;
        let uuid = fall.uuid;
        sim.publish_falls(vec![fall]);
        Ok(uuid)
    }
}

impl Simulation {
    pub(in crate::play::world) fn falling(
        &self,
        pos @ [x, y, z]: [i32; 3],
        state: BlockState,
        hurt: f32,
    ) -> io::Result<Falling> {
        let mut uuid = [0; 16];
        getrandom::fill(&mut uuid).map_err(io::Error::other)?;
        uuid[6] = (uuid[6] & 15) | 64;
        uuid[8] = (uuid[8] & 63) | 128;
        Ok(Falling {
            id: self.allocate()?,
            uuid,
            pose: EntityPose {
                pos: [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
                ..Default::default()
            },
            cancel_drop: crate::chunk::brush::is_brushable(&state),
            drop_item: true,
            tile: None,
            hurt_entities: hurt > 0.,
            hurt_max: 40,
            state,
            start: pos,
            ticks: 0,
            precise: false,
            landing: Default::default(),
            portal_cooldown: 0,
            distance: 0.,
            hurt,
        })
    }

    pub(in crate::play::world) fn publish_falls(&self, falls: Vec<Falling>) {
        if falls.is_empty() {
            return;
        }
        let mut groups = self.falls.lock().unwrap();
        for fall in falls {
            Arc::make_mut(groups.entry(fall.pose.chunk()).or_default()).push(fall);
        }
    }

    pub(in crate::play::world) fn tick_falling(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        let groups = {
            let falls = self.falls.lock().unwrap();
            chunks.entity_groups(live, &falls)
        };
        let range = self.dimension.build_range();
        if groups.is_empty() {
            return Ok(());
        }
        let lids = chunks.piston_lid_obstacles(6);
        for (key, group) in groups {
            let Some(loaded) = chunks.get(&key) else {
                continue;
            };
            if !self.gameplay_editable(loaded) || loaded.writing.strong_count() != 0 {
                continue;
            }
            let mut next = Vec::with_capacity(group.len());
            let mut drops = Vec::new();
            let mut departures = Vec::new();
            for original in group.iter() {
                let mut fall = original.clone();
                if self.above_ceiling(fall.pose.pos[1]) {
                    continue;
                }
                let Some(loaded) = chunks.get(&key) else {
                    next.push(original.clone());
                    continue;
                };
                let chunk = loaded.chunk.read().unwrap().clone();
                let start = fall.pose.pos;
                let Some(water) = fall.advance(self, live, &chunk, chunks, &lids)? else {
                    next.push(fall);
                    continue;
                };
                if fall.pose.validate().is_err() {
                    continue;
                }
                let pos @ [x, y, z] = water.unwrap_or_else(|| fall.block_pos());
                let landing = ChunkPos::new(x >> 4, z >> 4);
                if fall.pose.grounded || water.is_some() {
                    let chunk = if landing == key {
                        chunk
                    } else if let Some(loaded) = chunks.get(&landing) {
                        loaded.chunk.read().unwrap().clone()
                    } else {
                        next.push(original.clone());
                        continue;
                    };
                    fall.reflect();
                    if chunk
                        .block(x, y, z)
                        .is_some_and(|s| *s.name() == "minecraft:moving_piston")
                    {
                        // Do not overwrite a piston block entity during its move.
                        fall.pose.grounded = false;
                        fall.distance = 0.;
                        if fall.ticks <= 600 {
                            fall.drag();
                            next.push(fall);
                            continue;
                        }
                    } else if fall.cancel_drop {
                        if let Some(damage) = fall.damage(&chunk) {
                            self.falling_hit(chunks, ground, &fall, damage)?;
                        }
                        if !crate::chunk::brush::is_brushable(&fall.state) {
                            continue;
                        }
                        // BrushableBlock disables placement on landing. Its
                        // break effect uses the center of the falling body.
                        let mut center = fall.pose.pos;
                        center[1] += f64::from(0.98f32) * 0.5;
                        if let Some(id) = self.registry.block_id(&fall.state) {
                            chunks[&landing].effects.level_event_data(
                                center.map(|v| v.floor() as i32),
                                2001,
                                id,
                            );
                        }
                        if let Some(circuit) = self.circuit.upgrade()
                            && let Some(power) = circuit.get()
                        {
                            power.contact_event_at(
                                chunks,
                                self,
                                center,
                                "minecraft:block_destroy",
                                fall.contact_actor(&self.registry).as_ref(),
                            );
                        }
                        continue;
                    } else {
                        if crate::anvil::is_anvil(&fall.state.name().to_string_lossy()) {
                            if let Some(damage) = fall.damage(&chunk) {
                                use crate::random::RandomSource;
                                self.falling_hit(chunks, ground, &fall, damage)?;
                                let roll = farming::precipitation::with_level_random(|rng| {
                                    Ok(rng.next_float())
                                })?;
                                if let Some(next) = anvil_wear(&fall.state, roll) {
                                    if *next.name() == "minecraft:air" {
                                        chunks[&landing].effects.level_event(pos, 1029);
                                        continue;
                                    }
                                    fall.state = next;
                                }
                            }
                        } else if let Some(damage) = fall.damage(&chunk) {
                            self.falling_hit(chunks, ground, &fall, damage)?;
                        }
                        drop(chunk);
                        if fall.land(self, chunks, ground, flow, water)? {
                            continue;
                        }
                    }
                } else if fall.ticks <= 600
                    && (fall.ticks <= 100 || (y > range.start && y < range.end))
                {
                    // Safe Paper defaults finish the falling block tick
                    // before portal processing. A landing already removed it.
                    fall.drag();
                    if let Some(request) = self.object_portal(&mut fall, start, chunks) {
                        departures.push(request);
                    }
                    next.push(fall);
                    continue;
                }
                if fall.drop_item
                    && self.clock.rules().entity_drops
                    && self
                        .registry
                        .id("minecraft:item", &fall.state.name().to_string_lossy())
                        .is_some()
                {
                    let item = Item::new(&fall.state.name().to_string_lossy(), 1)?;
                    drops.extend(ground.prepare(
                        chunks,
                        ground::Source::Mob(fall.pose.pos),
                        vec![item],
                    )?);
                    if fall.pose.grounded && *fall.state.name() == farming::pointed::ID {
                        chunks[&landing].effects.level_event(pos, 1045);
                    }
                }
            }
            // Never hold the reward or publication locks over callbacks.
            // Retire each landing and publish any resulting items together.
            let _guard = self.rewards.read().unwrap();
            let mut falls = self.falls.lock().unwrap();
            for request in departures {
                self.detach_object(request, &mut next);
            }
            // Earlier groups may already have crossed into this cell.
            // Only retire the residents present at the start of this pass.
            if let Some(current) = falls.remove(&key)
                && !Arc::ptr_eq(&current, &group)
            {
                let visited: HashSet<_> = group.iter().map(|f| f.id).collect();
                next.extend(current.iter().filter(|f| !visited.contains(&f.id)).cloned());
            }
            let mut i = 0;
            while i < next.len() {
                let dest = next[i].pose.chunk();
                if dest == key {
                    i += 1;
                } else {
                    Arc::make_mut(falls.entry(dest).or_default()).push(next.swap_remove(i));
                }
            }
            if !next.is_empty() {
                falls.insert(key, Arc::new(next));
            }
            drop(falls);
            if !drops.is_empty() {
                ground.publish(drops);
            }
        }
        Ok(())
    }
}

impl World {
    pub(in crate::play) fn falling_snapshot<'a>(
        &self,
        area: impl Into<TrackingView<'a>>,
    ) -> Vec<Falling> {
        let view = area.into();
        let Some(sim) = self.mobs.get() else {
            return Vec::new();
        };
        let groups = {
            let falls = sim.falls.lock().unwrap();
            if falls.is_empty() {
                return Vec::new();
            }
            view.grid()
                .filter_map(|key| falls.get(&key).cloned())
                .collect::<Vec<_>>()
        };
        groups
            .iter()
            .flat_map(|group| group.iter().cloned())
            .collect()
    }
}

#[test]
fn anvil_impact_threshold_cap_and_wear() {
    assert_eq!(anvil_damage(0.), None);
    assert_eq!(anvil_damage(1.), None);
    assert_eq!(anvil_damage(1.25), Some(0.5));
    assert_eq!(anvil_damage(10.), Some(18.));
    assert_eq!(anvil_damage(30.), Some(40.));
    let mut state = BlockState::new("minecraft:anvil").with_property("facing", "east");
    for next in [
        "minecraft:chipped_anvil",
        "minecraft:damaged_anvil",
        "minecraft:air",
    ] {
        assert_eq!(anvil_wear(&state, 0.12), None);
        state = anvil_wear(&state, 0.119).unwrap();
        assert_eq!(*state.name(), next);
        if next != "minecraft:air" {
            assert_eq!(*state.property("facing").unwrap(), "east");
        }
    }
}
