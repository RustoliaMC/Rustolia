//! Bees cross the boundary between the entity store and a block entity
//! under the checkpoint guard. No guard is held while invoking listeners.
use super::*;
use crate::chunk::{Hive, Occupant};
use crate::nbt::Tag;
use crate::random::{LegacyRandomSource, RandomSource};

mod growth;
mod release;

type Pos = [i32; 3];

#[derive(Default)]
pub(in crate::play::world) struct Hives {
    current: bool,
    occupied: Vec<Entry>,
    random: Option<LegacyRandomSource>,
}

struct Entry {
    pos: Pos,
    hive: Hive,
    // Paper separates the retry timer from the saved age. Only the age
    // survives unload. Preserve retries on unrelated chunk publications.
    retries: Vec<i32>,
}

fn key([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn writable(sim: &Simulation, loaded: &Loaded) -> bool {
    sim.gameplay_editable(loaded) && loaded.writing.strong_count() == 0
}

fn center(pos: Pos) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

fn random() -> io::Result<LegacyRandomSource> {
    Ok(LegacyRandomSource::new(
        getrandom::u64().map_err(io::Error::other)? as i64,
    ))
}

fn hit(mob: &Mob) -> events::HitMob {
    events::HitMob {
        uuid: mob.uuid,
        kind: mob.kind.id(),
        pose: mob.pose,
        health: mob.health,
    }
}

impl Hives {
    pub(in crate::play::world) fn invalidate(&mut self) {
        self.current = false;
    }

    fn refresh(&mut self, chunk: &ChunkData) {
        let mut old = std::mem::take(&mut self.occupied);
        for tag in chunk.block_entities().unwrap_or_default() {
            let Tag::Compound(fields) = tag else { continue };
            if !matches!(fields.get("id"),Some(Tag::String(id)) if *id=="minecraft:beehive") {
                continue;
            }
            let [Some(Tag::Int(x)), Some(Tag::Int(y)), Some(Tag::Int(z))] =
                ["x", "y", "z"].map(|k| fields.get(k))
            else {
                continue;
            };
            let pos = [*x, *y, *z];
            let Ok(hive) = chunk.hive(*x, *y, *z) else {
                continue;
            };
            if hive.bees.is_empty() {
                continue;
            }
            let retries = if let Some(i) = old
                .iter()
                .position(|entry| entry.pos == pos && entry.hive == hive)
            {
                old.swap_remove(i).retries
            } else {
                hive.bees.iter().map(|bee| bee.ticks).collect()
            };
            self.occupied.push(Entry { pos, hive, retries });
        }
        self.current = true;
    }
}

/// Missing hives and full hives have different effects on the entry goal.
pub(super) fn hive_has_space(chunks: &Chunks, pos @ [x, y, z]: Pos) -> Option<bool> {
    let data = chunks.get(&key(pos))?.chunk.read().unwrap();
    Some(data.hive(x, y, z).ok()?.bees.len() < 3)
}

pub(super) fn fire_near(chunks: &Chunks, [x, y, z]: Pos) -> bool {
    for dx in -1..=1 {
        for dz in -1..=1 {
            let Some(loaded) = chunks.get(&key([x + dx, y, z + dz])) else {
                continue;
            };
            let data = loaded.chunk.read().unwrap();
            if (-1..=1).any(|dy| {
                data.block(x + dx, y + dy, z + dz)
                    .is_some_and(|s| *s.name() == "minecraft:fire")
            }) {
                return true;
            }
        }
    }
    false
}

impl Simulation {
    fn hive_state(&self, state: &BlockState) -> Option<BlockState> {
        let registered = self.registry.block_state(self.registry.block_id(state)?)?;
        Some(
            registered
                .pairs()
                .fold(state.clone(), |s, (k, v)| s.with_property(k, v)),
        )
    }

    pub(super) fn can_enter_hive(&self, chunks: &Chunks, pos: Pos) -> bool {
        chunks.get(&key(pos)).is_some_and(|c| writable(self, c))
            && hive_has_space(chunks, pos) == Some(true)
    }

    fn approve_bee_change(
        &self,
        mob: &Mob,
        pos: Pos,
        old: &BlockState,
        new: &BlockState,
        chunk: &Arc<ChunkData>,
    ) -> bool {
        let Some(handler) = &self.entity_change_block_events else {
            return true;
        };
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        owner.owns(key(pos))
            && owner.owns(mob.pose.chunk())
            && handler(events::EntityChangeBlockEvent {
                default_cancelled: false,
                source: events::EntityChangeSource::Mob(mob.id, hit(mob)),
                pos,
                old: old.clone(),
                new: new.clone(),
                chunk: chunk.clone(),
                owner,
            })
    }

    pub(super) fn bee_action(
        &self,
        chunks: &mut Chunks,
        resident: ChunkPos,
        id: i32,
    ) -> io::Result<()> {
        let bee = {
            let state = self.state.lock().unwrap();
            let Some(bee) = state
                .by_chunk
                .get(&resident)
                .and_then(|group| group.iter().find(|m| m.id == id && m.health > 0.))
            else {
                return Ok(());
            };
            bee.clone()
        };
        if bee.bee.grow_crops {
            return self.grow_crops(chunks, &bee);
        }
        let Some(pos @ [x, y, z]) = bee.bee.hive else {
            return Ok(());
        };
        if !bee.bee.request_entry
            || bee.has_leash()
            || distance(bee.pose.pos, center(pos)) >= 4.
            || fire_near(chunks, pos)
            || !self.can_enter_hive(chunks, pos)
        {
            return Ok(());
        }
        let data = chunks[&key(pos)].chunk.read().unwrap().clone();
        let mut hive = data.hive(x, y, z)?;
        let occupant = Occupant::capture(&bee);
        if !occupant.supported() {
            return Ok(());
        }
        if let Some(handler) = &self.enter_hive_events {
            let Some(owner) = self.owner.upgrade() else {
                return Ok(());
            };
            if !owner.owns(resident) || !owner.owns(key(pos)) {
                return Ok(());
            }
            let Some(actor) = chunks.get(&resident) else {
                return Ok(());
            };
            let blocks = actor.chunk.read().unwrap().clone();
            if !handler(events::EnterHiveEvent {
                entity: id,
                mob: hit(&bee),
                pos,
                nectar: bee.bee.nectar,
                baby: bee.baby(),
                chunks: HashMap::from([(key(pos), data.clone()), (resident, blocks)]),
                owner,
            }) {
                let mut state = self.state.lock().unwrap();
                if let Some(group) = state.by_chunk.get_mut(&resident)
                    && let Some(m) = Arc::make_mut(group)
                        .iter_mut()
                        .find(|m| m.id == id && m.uuid == bee.uuid)
                {
                    m.bee.cannot_enter = 400;
                }
                return Ok(());
            }
        }
        let loaded = chunks.get_mut(&key(pos)).unwrap();
        if !writable(self, loaded) {
            return Ok(());
        }
        hive.bees.push(occupant);
        if bee.bee.flower.is_some() && (hive.flower.is_none() || random()?.next_boolean()) {
            hive.flower = bee.bee.flower;
        }
        let mut updated = data.clone();
        Arc::make_mut(&mut updated).set_hive(pos, &hive)?;
        {
            let _checkpoint = self.rewards.read().unwrap();
            let mut state = self.state.lock().unwrap();
            let Some(group) = state.by_chunk.get_mut(&resident) else {
                return Ok(());
            };
            let Some(idx) = group.iter().position(|m| {
                m.id == id && m.uuid == bee.uuid && m.health > 0. && m.bee.request_entry
            }) else {
                return Ok(());
            };
            let mut published = loaded.chunk.write().unwrap();
            if !Arc::ptr_eq(&data, &published) {
                return Ok(());
            }
            *published = updated;
            Arc::make_mut(group).remove(idx);
            loaded.hives.invalidate();
            drop(published);
            self.dirty.mark(key(pos), loaded);
        }
        self.play_sound(
            "minecraft:block.beehive.enter",
            4,
            pos.map(f64::from),
            1.,
            1.,
        );
        Ok(())
    }

    pub(in crate::play::world) fn tick_hives(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        let mut active = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !writable(self, loaded) {
                continue;
            }
            if !loaded.hives.current {
                loaded.hives.refresh(&loaded.chunk.read().unwrap());
            }
            if !loaded.hives.occupied.is_empty()
                && live.tick_readiness(key).is_some_and(|s| {
                    matches!(
                        s.status,
                        FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                    )
                })
            {
                active.push(key);
            }
        }
        for key in active {
            let mut index = std::mem::take(&mut chunks.get_mut(&key).unwrap().hives);
            if index.random.is_none() {
                index.random = Some(random()?);
            }
            let rng = index.random.as_mut().unwrap();
            for entry in &mut index.occupied {
                self.tick_entry(chunks, entry, rng)?;
            }
            index.occupied.retain(|entry| !entry.hive.bees.is_empty());
            chunks.get_mut(&key).unwrap().hives = index;
        }
        Ok(())
    }
}
