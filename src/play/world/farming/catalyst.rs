//! SculkCatalystBlockEntity. Death routing runs under the entity checkpoint
//! guard. The same region resolves proposals and advances cursors in its
//! block entity phase, without holding the entity or chunk locks over hooks.
use super::*;
use crate::chunk::catalyst::{Catalyst, ID, LIMIT};
use crate::play::game::advancements::gameplay::{Entity, OwnerEvent};
use crate::random::RandomSource;
use crate::sculk::{Cursor, Level};

mod spread;

struct Listener {
    pos: Pos,
    active: AtomicBool,
}

pub(in crate::play::world) struct Catalysts(Vec<Listener>);

fn listeners(loaded: &Loaded) -> &[Listener] {
    &loaded
        .catalysts
        .get_or_init(|| {
            let data = loaded.chunk.read().unwrap();
            Catalysts(
                data.catalyst_positions()
                    .filter_map(|pos| {
                        if cell(pos) != data.pos() {
                            return None;
                        }
                        let catalyst = data.catalyst(pos).ok()?;
                        Some(Listener {
                            pos,
                            active: AtomicBool::new(
                                !catalyst.cursors.is_empty() || !catalyst.pending.is_empty(),
                            ),
                        })
                    })
                    .collect(),
            )
        })
        .0
}

fn writable(loaded: &Loaded, in_place_java: bool) -> bool {
    loaded.editable && (!loaded.copied || in_place_java) && loaded.writing.strong_count() == 0
}

pub(in crate::play::world) struct Bloom {
    origin: Pos,
    start: Pos,
    reward: i32,
    criterion: Option<([u8; 16], OwnerEvent)>,
}

impl Bloom {
    fn nearest(chunks: &Chunks, source: [f64; 3], in_place_java: bool) -> Option<Self> {
        // EuclideanGameEventListenerRegistry gates with block coordinates.
        // The dispatcher then sorts listeners by distance to their centers.
        let [x, y, z] = source.map(|v| v.floor() as i32);
        let mut nearest = None;
        let mut minimum = f64::INFINITY;
        for cx in (x.saturating_sub(8) >> 4)..=(x.saturating_add(8) >> 4) {
            for cz in (z.saturating_sub(8) >> 4)..=(z.saturating_add(8) >> 4) {
                let Some(loaded) = chunks
                    .get(&ChunkPos::new(cx, cz))
                    .filter(|loaded| writable(loaded, in_place_java))
                else {
                    continue;
                };
                for listener in listeners(loaded) {
                    let pos = listener.pos;
                    let distance = pos
                        .into_iter()
                        .zip([x, y, z])
                        .map(|(a, b)| f64::from(a.abs_diff(b)).powi(2))
                        .sum::<f64>();
                    if distance > 64. {
                        continue;
                    }
                    let d = pos
                        .into_iter()
                        .zip(source)
                        .map(|(a, b)| (f64::from(a) + 0.5 - b).powi(2))
                        .sum::<f64>();
                    if d < minimum {
                        minimum = d;
                        nearest = Some(pos);
                    }
                }
            }
        }
        Some(Self {
            origin: nearest?,
            start: [x, (source[1] + 0.5).floor() as i32, z],
            reward: 0,
            criterion: None,
        })
    }

    pub(in crate::play::world) fn enqueue(
        self,
        sim: &mobs::Simulation,
        chunks: &Chunks,
    ) -> io::Result<()> {
        let key = cell(self.origin);
        let loaded = &chunks[&key];
        {
            let mut snapshot = loaded.chunk.write().unwrap();
            let mut data = snapshot.catalyst(self.origin)?;
            data.enqueue(self.start, self.reward);
            Arc::make_mut(&mut *snapshot).save_catalyst(self.origin, &data)?;
        }
        if let Some(listener) = listeners(loaded)
            .iter()
            .find(|listener| listener.pos == self.origin)
        {
            listener.active.store(true, Ordering::Release);
        }
        sim.dirty.mark(key, loaded);
        if self.reward > 0
            && let Some((uuid, criterion)) = self.criterion
            && let Some(owner) = sim.owner.upgrade()
            && sim.players.cloud_shooter(uuid, &owner).is_some()
        {
            sim.players.credit_gameplay(uuid, || criterion);
        }
        Ok(())
    }
}

impl mobs::Simulation {
    pub(in crate::play::world) fn mob_bloom(
        &self,
        chunks: &Chunks,
        mob: &crate::mobs::Mob,
    ) -> io::Result<Option<Bloom>> {
        let in_place_java = self
            .circuit
            .upgrade()
            .is_some_and(|circuit| circuit.get().is_some_and(|power| power.in_place_java));
        let Some(mut bloom) = Bloom::nearest(chunks, mob.pose.pos, in_place_java) else {
            return Ok(None);
        };
        bloom.reward = mob.catalyst_reward(&mut reward_random()?);
        // Falling or burning can finish a kill while retaining the last
        // player credit. Another living attacker supersedes that credit.
        if let Some((uuid, _)) = mob.kill_credit
            && mob.attacker.is_none_or(|attacker| {
                self.owner
                    .upgrade()
                    .is_some_and(|owner| self.players.shot_player(attacker, &owner) == Some(uuid))
            })
        {
            bloom.criterion = Some((
                uuid,
                OwnerEvent::Killed {
                    victim: Entity::mob(mob),
                    source: self.criterion_source(
                        mob,
                        mob.damage_type,
                        mob.attacker,
                        mob.direct_hit,
                    ),
                    near_catalyst: true,
                },
            ));
        }
        Ok(Some(bloom))
    }
}

impl World {
    pub(in crate::play) fn player_bloom(
        &self,
        view: &View,
        source: [f64; 3],
        reward: i32,
        criterion: Option<([u8; 16], OwnerEvent)>,
    ) -> io::Result<bool> {
        if self.mobs.get().is_none() {
            return Ok(false);
        }
        let simulation = self.mobs.clone();
        let in_place_java = self.in_place_java();
        self.call(view.center, move |chunks| {
            let Some(mut bloom) = Bloom::nearest(chunks, source, in_place_java) else {
                return Ok(false);
            };
            bloom.reward = reward;
            bloom.criterion = criterion;
            bloom.enqueue(simulation.get().unwrap(), chunks)?;
            Ok(true)
        })?
    }
}

pub(in crate::play::world) fn tick_catalysts(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    live: &TickWorld,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    power: Option<&circuit::Simulation>,
) -> io::Result<()> {
    let Some(power) = power else { return Ok(()) };
    let mut due = Vec::new();
    for &key in chunks.ticking_keys().iter() {
        let Some(loaded) = chunks.get(&key) else {
            continue;
        };
        if !writable(loaded, ground.in_place_java) {
            continue;
        }
        let entries = listeners(loaded);
        if !entries.is_empty()
            && live.tick_readiness(key).is_some_and(|s| {
                matches!(
                    s.status,
                    FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
                )
            })
        {
            due.extend(
                entries
                    .iter()
                    .filter(|entry| entry.active.load(Ordering::Acquire))
                    .map(|entry| entry.pos),
            );
        }
    }
    if due.is_empty() {
        return Ok(());
    }
    due.sort_by_key(|&pos| cell(pos));
    precipitation::with_level_random(|random| {
        let mut patch = Patch::new(sim, chunks, ground);
        let mut pulses = Vec::new();
        let mut sounds = Vec::new();
        let mut updated = HashSet::new();
        for origin in due {
            let key = cell(origin);
            let Some(mut catalyst) = patch
                .terrain
                .get(&key)
                .and_then(|data| data.catalyst(origin).ok())
            else {
                continue;
            };
            let before = catalyst.clone();
            if !catalyst.pending.is_empty() {
                let count = catalyst.pending.len();
                approve(&patch, &mut catalyst);
                pulse(&mut patch, origin)?;
                for _ in 0..count {
                    pulses.push((origin, 0.6 + 0.4 * random.next_float()));
                }
            }
            let mut level = spread::Region {
                patch: &mut patch,
                origin,
                sounds: &mut sounds,
            };
            catalyst.cursors = spread::advance(&mut level, catalyst.cursors, random)?;
            if catalyst == before {
                continue;
            }
            Arc::make_mut(patch.terrain.get_mut(&key).unwrap()).save_catalyst(origin, &catalyst)?;
            updated.insert(key);
        }
        // Countdown-only updates have no corresponding block edits.
        for key in updated {
            patch.batch.updated.insert(key, patch.terrain[&key].clone());
        }
        patch
            .finish(chunks)?
            .publish(sim, chunks, ground, flow, Some(power))?;
        for (pos, pitch) in pulses {
            let loaded = chunks.get_mut(&cell(pos)).unwrap();
            loaded.schedule(pos, ID, 8, 0, power)?;
            let [x, y, z] = pos.map(f64::from);
            if let Some(id) = sim
                .registry
                .id("minecraft:particle_type", "minecraft:sculk_soul")
            {
                particle(
                    &sim.players,
                    id,
                    [x + 0.5, y + 1.15, z + 0.5],
                    [0.2, 0., 0.2, 0., 0., 0.],
                    2,
                );
            }
            if let Some(id) = sim.registry.id(
                "minecraft:sound_event",
                "minecraft:block.sculk_catalyst.bloom",
            ) {
                loaded.effects.block_sound(pos, id, 2., pitch, None);
            }
        }
        for (pos, name) in sounds {
            if let Some(id) = sim.registry.id("minecraft:sound_event", name)
                && let Some(loaded) = chunks.get(&cell(pos))
            {
                loaded.effects.block_sound(pos, id, 1., 1., None);
            }
        }
        Ok(())
    })
}

fn approve(patch: &Patch<'_>, catalyst: &mut Catalyst) {
    for mut cursor in catalyst.pending.drain(..) {
        if catalyst.cursors.len() == LIMIT {
            break;
        }
        if cursor.charge == 0 {
            continue;
        }
        if let Some(handler) = &patch.sim.sculk_bloom_events {
            let (Some(owner), Some(chunk)) = (
                patch.sim.owner.upgrade(),
                patch.terrain.get(&cell(cursor.pos)),
            ) else {
                continue;
            };
            let Some(charge) = handler(crate::play::SculkBloomEvent {
                pos: cursor.pos,
                charge: cursor.charge,
                owner,
                chunk: chunk.clone(),
            })
            .filter(|v| (0..=1000).contains(v)) else {
                continue;
            };
            cursor.charge = charge;
        }
        catalyst.cursors.push(cursor);
    }
}

fn pulse(patch: &mut Patch<'_>, pos @ [x, y, z]: Pos) -> io::Result<()> {
    let old = patch
        .block(pos)
        .ok_or_else(|| invalid("missing catalyst"))?;
    if old.property("bloom").is_some_and(|b| *b == "true") {
        return Ok(());
    }
    let new = old.clone().with_property("bloom", "true");
    let data = Arc::make_mut(patch.terrain.get_mut(&cell(pos)).unwrap());
    data.set_block(x, y, z, new.clone())
        .map_err(io::Error::other)?;
    patch.batch.notify_neighbors.push(patch.batch.edits.len());
    patch.batch.edits.push(Edit {
        pos,
        old,
        new,
        revision: data.block_revision(),
        fire_delay: None,
        thawed: false,
    });
    Ok(())
}
