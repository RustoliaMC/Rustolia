//! VillagerHostilesSensor, GolemSensor and village-defense summoning.
//! SpawnUtil runs after the movers publish. No mutable actor, random
//! stream or chunk lock may survive into either spawn listener.
use super::*;
use crate::registry::CollisionBox;

mod spawn;

#[derive(Default)]
pub(super) struct Defense {
    threats: Vec<(Point, Point, f64)>,
    golems: Vec<CollisionBox>,
    requests: Vec<(ChunkPos, i32, usize)>,
}

fn around(mob: &Mob, r: f64) -> CollisionBox {
    let body = mob.body(mob.pose.pos);
    CollisionBox {
        min: body.min.map(|v| v - r),
        max: body.max.map(|v| v + r),
    }
}

impl Defense {
    pub(super) fn observe(groups: &[Group]) -> Self {
        let mut seen = Self::default();
        for mob in groups
            .iter()
            .flat_map(|(_, g)| g.iter())
            .filter(|m| m.health > 0.)
        {
            let range = match mob.kind {
                Kind::IronGolem => {
                    seen.golems.push(mob.body(mob.pose.pos));
                    continue;
                }
                Kind::Pillager => 15.,
                Kind::Evoker | Kind::Ravager => 12.,
                Kind::Vindicator => 10.,
                Kind::Zombie | Kind::Drowned | Kind::Husk | Kind::ZombieVillager | Kind::Vex => 8.,
                _ => continue,
            };
            seen.threats.push((mob.pose.pos, mob.eyes(), range * range));
        }
        seen
    }

    pub(super) fn sense(&self, sim: &Simulation, mob: &mut Mob, block: &Read<'_>) {
        let ai = &mut mob.villager.ai;
        ai.golem_ttl = ai.golem_ttl.saturating_sub(1);
        let plan = ai.plan();
        let scan = plan.golem_scan == 0;
        plan.golem_scan = if scan { 199 } else { plan.golem_scan - 1 };
        let danger = plan.hostile_scan == 0;
        plan.hostile_scan = if danger { 19 } else { plan.hostile_scan - 1 };
        if scan {
            let bounds = around(mob, 16.);
            if self.golems.iter().any(|b| bounds.intersects_entity(b)) {
                mob.villager.ai.golem_ttl = 599;
            }
        }
        // Golems are detected through walls; hostiles require sight.
        if danger
            && self.threats.iter().any(|&(pos, eyes, range_sq)| {
                (0..3)
                    .map(|i| (mob.pose.pos[i] - pos[i]).powi(2))
                    .sum::<f64>()
                    <= range_sq
                    && crate::targeting::clear_path(&sim.registry, mob.eyes(), eyes, |[x, y, z]| {
                        block(x, y, z)
                    }) == Some(true)
            })
        {
            if mob.brain.panic <= 0 {
                mob.brain.path.clear();
                mob.brain.target = None;
            }
            mob.brain.panic = mob.brain.panic.max(21);
        }
    }
}

fn agrees(mob: &Mob, now: i64) -> bool {
    mob.villager.ai.golem_ttl == 0
        && mob
            .villager
            .last_slept
            .is_some_and(|tick| now.saturating_sub(tick) < 24000)
}

impl Village {
    pub(in crate::play::world::mobs) fn queue_defense(
        &mut self,
        moved: &mut HashMap<ChunkPos, Vec<Mob>>,
        live: &TickWorld,
    ) {
        for (&cell, group) in moved.iter_mut() {
            for m in group
                .iter_mut()
                .filter(|m| m.kind == Kind::Villager && m.health > 0.)
            {
                let gossip = std::mem::take(&mut m.villager.ai.plan().summon);
                let panic = self.now % 100 == 0 && (m.brain.panic > 0 || m.hurt_ticks > 0);
                if (gossip || panic)
                    && agrees(m, self.now)
                    && live
                        .chunk_state(cell)
                        .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
                {
                    self.defense
                        .requests
                        .push((cell, m.id, if panic { 3 } else { 5 }));
                }
            }
        }
        self.defense.requests.sort_unstable();
    }

    pub(in crate::play::world::mobs) fn defend(
        &self,
        sim: &Simulation,
        chunks: &Chunks,
        live: &TickWorld,
    ) -> io::Result<()> {
        for &(cell, id, quorum) in &self.defense.requests {
            if !live.owns(cell) {
                continue;
            }
            let groups = sim.mob_snapshot(cell);
            let nearby = || {
                groups.iter().flat_map(|g| g.iter()).filter(|m| {
                    m.kind == Kind::Villager
                        && m.health > 0.
                        && chunks.contains_key(&m.pose.chunk())
                        && live.owns(m.pose.chunk())
                })
            };
            let Some(caller) = nearby().find(|m| m.id == id && agrees(m, self.now)) else {
                continue;
            };
            let bounds = around(caller, 10.);
            let voters: Vec<_> = nearby()
                .filter(|m| bounds.intersects_entity(&m.body(m.pose.pos)))
                .collect();
            if voters
                .iter()
                .filter(|m| agrees(m, self.now))
                .take(quorum)
                .count()
                < quorum
            {
                continue;
            }
            let origin = caller.pose.pos.map(|v| v.floor() as i32);
            let outcome = spawn::attempt(sim, chunks, live, origin)?;
            let everyone = match outcome {
                spawn::Result::Skipped => continue,
                spawn::Result::Abort => false,
                spawn::Result::Summon(_) => true,
            };
            let mut state = sim.state.lock().unwrap();
            for voter in voters.into_iter().filter(|m| everyone || m.id == id) {
                if let Some(group) = state.by_chunk.get_mut(&voter.pose.chunk())
                    && let Some(v) = Arc::make_mut(group)
                        .iter_mut()
                        .find(|m| m.id == voter.id && m.uuid == voter.uuid)
                {
                    v.villager.ai.golem_ttl = 599;
                }
            }
            if let spawn::Result::Summon(mob) = outcome {
                state.insert(*mob)
            }
        }
        Ok(())
    }
}
