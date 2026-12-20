//! TradeWithVillager and the two Villager reputation events. All queries
//! stay on the ticking owner. Line-of-sight tests run without the state lock.
use super::*;
use crate::random::RandomSource;
type Point = [f64; 3];
type Read<'a> = dyn Fn(i32, i32, i32) -> Option<u32> + 'a;

fn distance(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(u, v)| (u - v).powi(2)).sum()
}

fn adjacent(origin: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (-1..=1).flat_map(move |z| (-1..=1).map(move |x| ChunkPos::new(origin.x + x, origin.z + z)))
}

impl Simulation {
    fn visible_villager(&self, from: Point, candidate: &Mob, read: &Read<'_>) -> bool {
        candidate.health > 0.
            && candidate.kind == Kind::Villager
            && crate::targeting::clear_path(&self.registry, from, candidate.eyes(), |[x, y, z]| {
                read(x, y, z)
            }) == Some(true)
    }

    pub(super) fn village_gossip(
        &self,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        live: &TickWorld,
        read: &Read<'_>,
    ) {
        let now = self.clock.game_time();
        let loaded = |key: ChunkPos| {
            live.chunk_state(key)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
        };
        let ticking = |key: ChunkPos| live.owns(key) && loaded(key);
        let mut opportunities = Vec::new();
        let mut social = nearby::Cells::default();
        for (&key, group) in next.iter() {
            for (i, mob) in group.iter().enumerate() {
                if !village::Village::social(mob, now) {
                    continue;
                }
                social.insert(mob.pose.pos, (key, i));
                // Stagger sensor updates. Walking targets come from the
                // existing idle and meeting-point activities.
                if mob.ticks.wrapping_add(mob.id).rem_euclid(20) == 0 && ticking(key) {
                    opportunities.push((mob.id, key, i));
                }
            }
        }
        opportunities.sort_unstable_by_key(|&(id, _, _)| id);
        for (id, key, i) in opportunities {
            let mob = &next[&key][i];
            if !village::Village::social(mob, now) {
                continue;
            }
            // Earlier conversations may have made a neighbor unavailable.
            // Preserve the old Z/X/member tie break across cell boundaries.
            let nearest = social
                .around(mob.pose.pos, 5_f64.sqrt())
                .filter_map(|&(cell, j)| {
                    let other = &next[&cell][j];
                    if other.id == id || !village::Village::social(other, now) {
                        return None;
                    }
                    let d = distance(mob.pose.pos, other.pose.pos);
                    (d <= 5. && loaded(cell)).then_some((d, cell, j))
                })
                .fold(
                    None,
                    |best: Option<(f64, ChunkPos, usize)>, (d, cell, j)| {
                        if best
                            .is_none_or(|(old, p, n)| (d, cell.z, cell.x, j) < (old, p.z, p.x, n))
                            && self.visible_villager(mob.eyes(), &next[&cell][j], read)
                        {
                            Some((d, cell, j))
                        } else {
                            best
                        }
                    },
                );
            let Some((_, cell, j)) = nearest else {
                continue;
            };
            let eyes = mob.eyes();
            let (gossip, source_eyes) = if ticking(cell) {
                let source = &mut next.get_mut(&cell).unwrap()[j];
                source.villager.ai.plan().last_gossip = now;
                source.brain.look_target = Some(eyes);
                source.brain.look_ticks = 2;
                (source.villager.gossip.clone(), source.eyes())
            } else {
                let source = &next[&cell][j];
                (source.villager.gossip.clone(), source.eyes())
            };
            let eyes = source_eyes;
            let listener = &mut next.get_mut(&key).unwrap()[i];
            listener.brain.look_target = Some(eyes);
            listener.brain.look_ticks = 2;
            let plan = listener.villager.ai.plan();
            plan.last_gossip = now;
            plan.summon = true;
            if let Some(scores) = gossip {
                let mut rng = listener.brain.rng();
                listener.villager.hear(&scores, &mut rng);
                listener.brain.random = rng.state().seed;
            }
        }
    }

    fn witness(&self, victim: &Mob, other: &Mob, read: &Read<'_>) -> bool {
        // NearestLivingEntitySensor uses Mob's 16-block follow range.
        let radius = if other
            .effects
            .get(crate::effects::Kind::Invisibility)
            .is_some()
        {
            2.
        } else {
            16.
        };
        other.id != victim.id
            && distance(victim.pose.pos, other.pose.pos) <= radius * radius
            && self.visible_villager(victim.eyes(), other, read)
    }

    pub(super) fn tell_witnesses(
        &self,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        victim: &Mob,
        killer: [u8; 16],
        read: &Read<'_>,
    ) {
        for cell in adjacent(victim.pose.chunk()) {
            if let Some(group) = next.get_mut(&cell) {
                for other in group {
                    if self.witness(victim, other, read) {
                        other.villager.witness(killer);
                    }
                }
            }
        }
    }

    // Direct, sweep and projectile batches may also include the living
    // witnesses. Apply each report to the published survivor, never an
    // earlier clone and never a stale last_hurt_by_player credit.
    pub(super) fn publish_witnessed(
        &self,
        chunks: &Chunks,
        impacts: Vec<Impact>,
        silverfish: Vec<Mob>,
    ) -> usize {
        let mut notices = Vec::new();
        for victim in impacts.iter().map(|i| &i.mob) {
            let Some(killer) = victim.villager.murderer else {
                continue;
            };
            let Some(live) = self.owner.upgrade() else {
                continue;
            };
            let read = |x: i32, y: i32, z: i32| {
                let key = ChunkPos::new(x >> 4, z >> 4);
                let cell = chunks
                    .get(&key)
                    .filter(|c| c.editable && !c.copied && live.owns(key))?;
                self.registry
                    .block_id(cell.chunk.read().unwrap().block(x, y, z)?)
            };
            self.area_targets(chunks, &live, victim.pose.chunk(), |key, i, other| {
                if self.witness(victim, other, &read) {
                    notices.push((key, i, other.id, killer));
                }
            });
        }
        let kills = self.publish_impacts(impacts, silverfish);
        if !notices.is_empty() {
            let mut state = self.state.lock().unwrap();
            for (key, i, id, killer) in notices {
                if let Some(mob) = state
                    .by_chunk
                    .get_mut(&key)
                    .and_then(|group| Arc::make_mut(group).get_mut(i))
                    .filter(|m| m.id == id && m.health > 0. && m.kind == Kind::Villager)
                {
                    mob.villager.witness(killer);
                }
            }
        }
        kills
    }
}
