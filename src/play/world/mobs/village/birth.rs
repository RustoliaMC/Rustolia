//! VillagerMakeLove uses food and vacant HOME tickets, independently of
//! Animal's love timers, breeder statistics and experience rewards.
use super::*;

type Terrain = HashMap<ChunkPos, Arc<ChunkData>>;
type Moved = HashMap<ChunkPos, Vec<Mob>>;

#[derive(Clone, Copy)]
struct Candidate {
    cell: ChunkPos,
    offset: usize,
    id: i32,
    pos: Point,
    eyes: Point,
    pair: Option<(i32, i64)>,
}

impl Candidate {
    fn get(self, groups: &mut Moved) -> &mut Mob {
        &mut groups.get_mut(&self.cell).unwrap()[self.offset]
    }

    fn collect(groups: &mut Moved, live: &TickWorld, now: i64) -> Vec<Self> {
        let mut willing = Vec::new();
        for (&cell, group) in groups.iter_mut() {
            if !live
                .chunk_state(cell)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            for (offset, mob) in group.iter_mut().enumerate() {
                if mob.kind != Kind::Villager {
                    continue;
                }
                let plan = mob.villager.ai.plan();
                let pair = plan.pair.take();
                plan.gaze = None;
                if plan.activity != activity::IDLE
                    || now < plan.next_partner
                    || mob.health <= 0.
                    || mob.age != 0
                    || mob.brain.panic > 0
                    || mob.hurt_ticks != 0
                    || mob.villager.ai.sleeping.is_some()
                    || mob.villager.ai.hiding(now)
                    || mob.villager.trades.customer().is_some()
                    || mob.villager.food_count() < 12
                {
                    continue;
                }
                willing.push(Self {
                    cell,
                    offset,
                    id: mob.id,
                    pos: mob.pose.pos,
                    eyes: mob.eyes(),
                    pair,
                });
            }
        }
        willing.sort_by_key(|v| v.id);
        willing
    }

    fn mate(
        self,
        sim: &Simulation,
        block: &Read<'_>,
        candidates: &nearby::Cells<Self>,
        busy: &HashSet<i32>,
    ) -> Option<(Self, f64)> {
        candidates
            .around(self.pos, if self.pair.is_some() { 16. } else { 8. })
            .filter(|other| {
                other.id != self.id
                    && !busy.contains(&other.id)
                    && match (self.pair, other.pair) {
                        (Some((id, deadline)), Some((other_id, end))) => {
                            id == other.id && other_id == self.id && deadline == end
                        }
                        (None, None) => true,
                        _ => false,
                    }
            })
            .filter_map(|&other| {
                let d = (0..3)
                    .map(|i| (self.pos[i] - other.pos[i]).powi(2))
                    .sum::<f64>();
                // InteractWith searches eight blocks. The running behaviour
                // keeps checking the nearest visible living entities memory.
                if d > if self.pair.is_some() {
                    16. * 16.
                } else {
                    8. * 8.
                } {
                    return None;
                }
                (crate::targeting::clear_path(&sim.registry, self.eyes, other.eyes, |[x, y, z]| {
                    block(x, y, z)
                }) == Some(true))
                .then_some((other, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.id.cmp(&b.0.id)))
    }
}

impl Village {
    fn vacant_bed(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        block: &Read<'_>,
        mob: &Mob,
    ) -> Option<Pos> {
        let origin = mob.pose.pos.map(|n| n.floor() as i32);
        let [x, _, z] = origin;
        for cx in (x - 48) >> 4..=(x + 48) >> 4 {
            for cz in (z - 48) >> 4..=(z + 48) >> 4 {
                let Some(loaded) = chunks.get(&ChunkPos::new(cx, cz)) else {
                    continue;
                };
                if !loaded.editable || loaded.copied || loaded.writing.strong_count() != 0 {
                    continue;
                }
                for site in &loaded.village_sites.points {
                    if site.kind.id == HOME
                        && self.tickets.get(&site.pos).copied().unwrap_or_default() == 0
                        && distance(center(origin), site.pos) <= 48. * 48.
                        && mob.reaches_poi(
                            &sim.registry,
                            block,
                            site.pos,
                            site.kind.valid_range as u32,
                        )
                    {
                        return Some(site.pos);
                    }
                }
            }
        }
        None
    }

    pub(in crate::play::world::mobs) fn births(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        groups: &mut Moved,
        terrain: &Terrain,
        block: &Read<'_>,
        live: &TickWorld,
    ) -> io::Result<()> {
        if sim.dimension != crate::level::BuiltinDimension::Overworld {
            return Ok(());
        }
        let candidates = Candidate::collect(groups, live, self.now);
        let mut local = nearby::Cells::default();
        for &candidate in &candidates {
            local.insert(candidate.pos, candidate);
        }
        let mut busy = HashSet::new();
        // Keep the same initiating villager and RNG when a pair crosses a
        // chunk boundary. Recheck both actors after this tick's movement.
        for &source in &candidates {
            if busy.contains(&source.id) {
                continue;
            }
            let Some((target, d)) = source.mate(sim, block, &local, &busy) else {
                let first = source.get(groups);
                let mut random = first.brain.rng();
                first.villager.ai.plan().next_partner =
                    self.now + 30 + i64::from(random.next_bounded(31));
                first.brain.random = random.state().seed;
                busy.insert(source.id);
                continue;
            };
            busy.extend([source.id, target.id]);
            let first = source.get(groups);
            let mut random = first.brain.rng();
            let birth = source.pair.map_or_else(
                || self.now + 275 + i64::from(random.next_bounded(50)),
                |(_, end)| end,
            );
            let hearts = d <= 5. && self.now < birth && random.next_bounded(35) == 0;
            first.brain.random = random.state().seed;
            if self.now < birth {
                for (this, other) in [(source, target), (target, source)] {
                    let parent = this.get(groups);
                    let plan = parent.villager.ai.plan();
                    plan.pair = Some((other.id, birth));
                    plan.gaze = Some((other.pos, other.eyes));
                    if source.pair.is_none() {
                        parent.brain.heart_sequence = parent.brain.heart_sequence.wrapping_add(1);
                    }
                    if hearts {
                        parent.villager.ai.hearts = parent.villager.ai.hearts.wrapping_add(1);
                    }
                }
                continue;
            }
            if self.now != birth || d > 5. {
                continue;
            }
            // Both parents have already eaten when the bed search or
            // EntityBreedEvent fails. Neither has started a cooldown yet.
            for p in [source, target] {
                p.get(groups).villager.consume_food();
            }
            let Some(home) = self.vacant_bed(sim, chunks, block, source.get(groups)) else {
                for p in [source, target] {
                    let ai = &mut p.get(groups).villager.ai;
                    ai.unhappy = ai.unhappy.wrapping_add(1);
                }
                continue;
            };
            let roll = random.next_double();
            source.get(groups).brain.random = random.state().seed;
            let a = &groups[&source.cell][source.offset];
            let b = &groups[&target.cell][target.offset];
            let point = source.pos.map(|n| n.floor() as i32);
            let mut child = sim.spawn(Kind::Villager, source.pos, false)?;
            child.age = -24000;
            child.villager.biome = if roll < 0.5 {
                natural::habitat::biome(sim, terrain, point).map_or(a.villager.biome, |name| {
                    Villager::for_biome(&name.to_string_lossy())
                })
            } else if roll < 0.75 {
                a.villager.biome
            } else {
                b.villager.biome
            };
            let Some(chunk) = terrain.get(&source.cell) else {
                continue;
            };
            if sim.breed_event(terrain, a, b, &child, 0).is_none() {
                continue;
            }
            for p in [source, target] {
                p.get(groups).age = 6000
            }
            if sim.approve_creature(&child, events::CreatureSpawnReason::Breeding, || {
                chunk.clone()
            }) {
                *self.tickets.entry(home).or_default() += 1;
                child.villager.home = Some(home);
                child.villager.ai.hearts = 1;
                groups.get_mut(&source.cell).unwrap().push(child);
            }
        }
        Ok(())
    }
}
