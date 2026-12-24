//! CreakingHeartBlockEntity. Only the protector UUID survives chunk unload.
//! Resolve and publish on the current owner, never loading a neighbor here.
use super::*;
use crate::chunk::heart::ID;
use crate::mobs::Target;
use crate::nbt::Tag;
use crate::random::RandomSource;

mod resin;
mod spawn;

type Pos = [i32; 3];
type Uuid = [u8; 16];

#[derive(Default)]
pub(in crate::play::world) struct Hearts {
    current: bool,
    entries: Vec<(Pos, Clock)>,
}

#[derive(Clone, Copy, Default)]
struct Clock {
    tick: i8,
    uuid: Option<Uuid>,
    last: Option<ChunkPos>,
    signal: u8,
    missing: u8,
    stuck: u8,
    strikes: u32,
    emitter: u8,
    target: [f64; 3],
}

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn center(p: Pos) -> [f64; 3] {
    p.map(|n| f64::from(n) + 0.5)
}

fn distance2(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

fn writable(sim: &Simulation, loaded: &Loaded) -> bool {
    sim.gameplay_editable(loaded) && loaded.writing.strong_count() == 0
}

fn axis(s: &BlockState) -> usize {
    match s.property("axis").map(|a| a.to_string_lossy()).as_deref() {
        Some("x") => 0,
        Some("z") => 2,
        _ => 1,
    }
}

fn uprooted(s: &BlockState) -> bool {
    s.property("creaking_heart_state")
        .is_none_or(|value| *value == "uprooted")
}

pub(in crate::play::world) fn heart_protects(chunks: &Chunks, mob: &Mob) -> bool {
    mob.creaking_home.is_none_or(|pos| {
        chunks.get(&cell(pos)).is_some_and(|l| {
            !l.copied
                && l.chunk
                    .read()
                    .unwrap()
                    .heart(pos)
                    .is_ok_and(|link| link == Some(mob.uuid))
        })
    })
}

impl Hearts {
    pub(in crate::play::world) fn invalidate(&mut self) {
        self.current = false;
    }

    pub(in crate::play::world) fn signal(&self, pos: Pos) -> u8 {
        self.entries
            .iter()
            .find(|(p, _)| *p == pos)
            .map_or(0, |(_, c)| c.signal)
    }

    fn refresh(&mut self, data: &ChunkData) {
        let mut old = std::mem::take(&mut self.entries);
        for tag in data.block_entities().unwrap_or_default() {
            let Tag::Compound(fields) = tag else { continue };
            if !matches!(fields.get("id"), Some(Tag::String(id)) if *id == ID) {
                continue;
            }
            let [Some(Tag::Int(x)), Some(Tag::Int(y)), Some(Tag::Int(z))] =
                ["x", "y", "z"].map(|k| fields.get(k))
            else {
                continue;
            };
            let pos = [*x, *y, *z];
            if !data
                .block(*x, *y, *z)
                .is_some_and(|s| *s.name() == ID && !uprooted(s))
            {
                continue;
            }
            let Ok(uuid) = data.heart(pos) else { continue };
            let c = if let Some(i) = old.iter().position(|(p, c)| *p == pos && c.uuid == uuid) {
                old.swap_remove(i).1
            } else {
                Clock {
                    uuid,
                    ..Clock::default()
                }
            };
            self.entries.push((pos, c));
        }
        self.current = true;
    }
}

impl Simulation {
    fn awake(&self) -> bool {
        self.dimension == crate::level::BuiltinDimension::Overworld
            && (12600..23401).contains(&self.clock.climate().0)
    }

    fn surrounded(&self, chunks: &Chunks, pos: Pos, state: &BlockState) -> Option<bool> {
        let a = axis(state);
        for offset in [-1, 1] {
            let mut other = pos;
            other[a] += offset;
            let [x, y, z] = other;
            if !self.dimension.build_range().contains(&y) {
                return Some(false);
            }
            let data = chunks
                .get(&cell(other))
                .filter(|l| writable(self, l))?
                .chunk
                .read()
                .unwrap();
            let s = data.block(x, y, z)?;
            if !farming::pale_log(s) || axis(s) != a {
                return Some(false);
            }
        }
        Some(true)
    }

    pub(in crate::play::world) fn place_heart(
        &self,
        chunks: &Chunks,
        pos: Pos,
        state: BlockState,
    ) -> Option<BlockState> {
        let mode = if !self.surrounded(chunks, pos, &state)? {
            "uprooted"
        } else if self.awake() {
            "awake"
        } else {
            "dormant"
        };
        Some(state.with_property("creaking_heart_state", mode))
    }

    pub(in crate::play::world) fn awaken_heart(
        &self,
        chunks: &mut Chunks,
        pos @ [x, y, z]: Pos,
    ) -> io::Result<()> {
        let Some(loaded) = chunks.get(&cell(pos)).filter(|c| writable(self, c)) else {
            return Ok(());
        };
        let base = loaded.chunk.read().unwrap().clone();
        let Some(old) = base
            .block(x, y, z)
            .filter(|s| *s.name() == ID && uprooted(s))
        else {
            return Ok(());
        };
        if base.heart(pos).is_err() {
            return Ok(());
        }
        let Some(new) = self
            .place_heart(chunks, pos, old.clone())
            .filter(|s| !uprooted(s))
        else {
            return Ok(());
        };
        let loaded = chunks.get_mut(&cell(pos)).unwrap();
        Arc::make_mut(&mut *loaded.chunk.write().unwrap())
            .set_block(x, y, z, new.clone())
            .map_err(io::Error::other)?;
        loaded.hearts.invalidate();
        self.dirty.mark(cell(pos), loaded);
        loaded.publish(pos, old, &new);
        Ok(())
    }

    fn protector(
        &self,
        live: &TickWorld,
        pos: Pos,
        uuid: Uuid,
        last: Option<ChunkPos>,
    ) -> Option<Arc<Vec<Mob>>> {
        // The limit is 34 blocks. A protector just past the second chunk
        // boundary must still be found for the distance check.
        let home = cell(pos);
        let (key, group) = {
            let state = self.state.lock().unwrap();
            let surrounding = (-3..=3)
                .flat_map(|dz| (-3..=3).map(move |dx| ChunkPos::new(home.x + dx, home.z + dz)));
            last.into_iter().chain(surrounding).find_map(|key| {
                let group = state.by_chunk.get(&key)?;
                group
                    .iter()
                    .any(|m| {
                        m.kind == Kind::Creaking && m.uuid == uuid && m.creaking_home == Some(pos)
                    })
                    .then(|| (key, group.clone()))
            })?
        };
        live.owns(key).then_some(group)
    }

    pub(in crate::play::world) fn remove_protector(
        &self,
        live: &TickWorld,
        pos: Pos,
        id: Uuid,
        destroyed: bool,
    ) {
        let Some(group) = self.protector(live, pos, id, None) else {
            return;
        };
        let Some(key) = group.iter().find(|m| m.uuid == id).map(|m| m.pose.chunk()) else {
            return;
        };
        drop(group);
        let mut state = self.state.lock().unwrap();
        if let Some(group) = state.by_chunk.get_mut(&key)
            && let Some(m) = Arc::make_mut(group)
                .iter_mut()
                .find(|m| m.uuid == id && m.creaking_home == Some(pos))
        {
            m.retire_creaking(destroyed);
        }
    }

    pub(in crate::play::world) fn tick_hearts(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        let mut active = Vec::new();
        for &key in chunks.ticking_keys().iter() {
            let Some(loaded) = chunks.visible.get_mut(&key) else {
                continue;
            };
            if !writable(self, loaded) {
                continue;
            }
            if !loaded.hearts.current {
                loaded.hearts.refresh(&loaded.chunk.read().unwrap());
            }
            if !loaded.hearts.entries.is_empty()
                && live.owns(key)
                && live.tick_readiness(key).is_some_and(|s| {
                    matches!(
                        s.status,
                        FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                    )
                })
            {
                for (i, (pos, c)) in loaded.hearts.entries.iter_mut().enumerate() {
                    // A dormant, unlinked heart only needs its slow update.
                    if c.tick >= 0 && c.uuid.is_none() && c.emitter == 0 && c.signal == 0 {
                        c.tick -= 1;
                    } else {
                        active.push((key, i, *pos, *c));
                    }
                }
            }
        }
        if active.is_empty() {
            return Ok(());
        }
        let players = self.players.mob_targets();
        for (key, i, pos, mut clock) in active {
            self.tick_heart(chunks, live, ground, flow, &players, pos, &mut clock)?;
            chunks.get_mut(&key).unwrap().hearts.entries[i].1 = clock;
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Keep owner-local state and inputs explicit at the simulation call site"
    )]
    fn tick_heart(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        players: &[Target],
        pos @ [x, y, z]: Pos,
        c: &mut Clock,
    ) -> io::Result<()> {
        let key = cell(pos);
        let old = chunks[&key]
            .chunk
            .read()
            .unwrap()
            .block(x, y, z)
            .filter(|s| *s.name() == ID && !uprooted(s))
            .cloned();
        let Some(old) = old else {
            chunks.get_mut(&key).unwrap().hearts.invalidate();
            return Ok(());
        };
        let previous = c.uuid;
        let group = c.uuid.and_then(|id| self.protector(live, pos, id, c.last));
        let guardian = group
            .as_ref()
            .and_then(|g| g.iter().find(|m| Some(m.uuid) == c.uuid));
        if let Some(m) = guardian {
            c.last = Some(m.pose.chunk());
            c.missing = 0;
        } else if c.uuid.is_some() {
            c.missing += 1;
            if c.missing >= 30 {
                c.uuid = None;
                c.missing = 0;
                c.strikes = 0;
                c.stuck = 0;
            }
        }
        let mut bottom = center(pos);
        bottom[1] = f64::from(y);
        let distance = guardian.map(|m| distance2(bottom, m.pose.pos).sqrt());
        let signal = distance.map_or(0, |d| 15 - (d.clamp(0., 32.) / 32. * 15.).floor() as u8);
        if c.signal != signal {
            c.signal = signal;
            chunks.get_mut(&key).unwrap().container_changed(pos);
        }
        self.resin_response(chunks, ground, flow, pos, c, guardian, &old)?;
        let mut new = old.clone();
        let mut spawned = None;
        c.tick -= 1;
        if c.tick < -1 {
            c.tick =
                farming::precipitation::with_level_random(|r| Ok(20 + r.next_bounded(5) as i8))?;
            let awake = self.awake();
            let supported = if c.uuid.is_some() {
                Some(true)
            } else {
                self.surrounded(chunks, pos, &old)
            };
            if let Some(supported) = supported {
                let mode = if !supported {
                    "uprooted"
                } else if awake {
                    "awake"
                } else {
                    "dormant"
                };
                new = new.with_property("creaking_heart_state", mode);
                if let Some(m) = guardian {
                    let body = m.body(m.pose.pos);
                    let inside = players.iter().any(|p| {
                        let mut eye = p.pos;
                        eye[1] += p.eye;
                        (0..3).all(|a| eye[a] >= body.min[a] && eye[a] < body.max[a])
                    });
                    c.stuck = if inside { c.stuck + 1 } else { 0 };
                    if (!awake && !m.persistent)
                        || !Mob::within_heart_tether(m.pose.pos, pos)
                        || c.stuck > 4
                    {
                        self.remove_protector(live, pos, m.uuid, false);
                        c.uuid = None;
                        c.stuck = 0;
                        c.strikes = 0;
                    }
                } else if supported && awake && c.uuid.is_none() {
                    spawned = self.spawn_protector(chunks, live, pos, players)?;
                    c.uuid = spawned.as_ref().map(|m| m.uuid);
                }
            }
        }
        if old == new && previous == c.uuid {
            return Ok(());
        }
        let loaded = chunks.get_mut(&key).unwrap();
        let mut data = loaded.chunk.read().unwrap().clone();
        if old != new {
            Arc::make_mut(&mut data)
                .set_block(x, y, z, new.clone())
                .map_err(io::Error::other)?;
        }
        if previous != c.uuid {
            Arc::make_mut(&mut data).set_heart(pos, c.uuid)?;
        }
        let point = spawned.as_ref().map(|m| {
            self.mob_event(m, "minecraft:entity_place");
            m.pose.pos
        });
        {
            let _checkpoint = self.rewards.read().unwrap();
            let mut state = self.state.lock().unwrap();
            *loaded.chunk.write().unwrap() = data;
            if let Some(mob) = spawned {
                state.insert(mob);
            }
            self.dirty.mark(key, loaded);
        }
        if uprooted(&new) {
            loaded.hearts.invalidate();
        }
        loaded.publish(pos, &old, &new);
        if let Some(point) = point {
            self.play_sound("minecraft:entity.creaking.spawn", 5, point, 1., 1.);
            self.play_sound(
                "minecraft:block.creaking_heart.spawn",
                4,
                center(pos),
                1.,
                1.,
            );
        }
        Ok(())
    }
}
