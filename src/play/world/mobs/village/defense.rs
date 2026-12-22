//! VillagerHostilesSensor, GolemSensor and village-defense summoning.
//! SpawnUtil runs after the movers publish. No mutable actor, random
//! stream or chunk lock may survive into either spawn listener.
use super::*;
use crate::registry::CollisionBox;

mod spawn;

#[derive(Default)]
pub(super) struct Defense {
    threats: nearby::Cells<(Point, Point, f64)>,
    pub(super) children: Vec<Child>,
    golems: Vec<CollisionBox>,
    requests: Vec<(ChunkPos, i32, usize)>,
}

#[derive(Clone, Copy)]
pub(super) struct Child {
    pub id: i32,
    pub pos: Point,
    pub eyes: Point,
    pub chasing: Option<i32>,
}

const FLOWER_TICKS: u8 = 80;

fn flower_ticks(current: u8, can_offer: bool, start: bool) -> u8 {
    if !can_offer {
        0
    } else if current != 0 {
        current - 1
    } else if start {
        FLOWER_TICKS
    } else {
        0
    }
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
                Kind::Villager if mob.baby() && mob.villager.ai.sleeping.is_none() => {
                    seen.children.push(Child {
                        id: mob.id,
                        pos: mob.pose.pos,
                        eyes: mob.eyes(),
                        chasing: mob.villager.ai.current_plan().and_then(|p| p.chasing),
                    });
                    continue;
                }
                Kind::IronGolem => {
                    seen.golems.push(mob.body(mob.pose.pos));
                    continue;
                }
                Kind::Pillager => 15.,
                Kind::Evoker | Kind::Ravager | Kind::Illusioner => 12.,
                Kind::Vindicator | Kind::Zoglin => 10.,
                Kind::Zombie | Kind::Drowned | Kind::Husk | Kind::ZombieVillager | Kind::Vex => 8.,
                _ => continue,
            };
            seen.threats
                .insert(mob.pose.pos, (mob.pose.pos, mob.eyes(), range * range));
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
            && self
                .threats
                .around(mob.pose.pos, 15.)
                .any(|&(pos, eyes, range_sq)| {
                    (0..3)
                        .map(|i| (mob.pose.pos[i] - pos[i]).powi(2))
                        .sum::<f64>()
                        <= range_sq
                        && crate::targeting::clear_path(
                            &sim.registry,
                            mob.eyes(),
                            eyes,
                            |[x, y, z]| block(x, y, z),
                        ) == Some(true)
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
    pub(in crate::play::world::mobs) fn offer_flower(
        &self,
        sim: &Simulation,
        mob: &mut Mob,
        fighting: bool,
    ) -> bool {
        if mob.kind != Kind::IronGolem {
            return false;
        }
        let before = mob.brain.graze_ticks;
        let daytime = (10..12000).contains(&self.day.rem_euclid(24000));
        let free = daytime
            && !fighting
            && mob.brain.prey.is_none()
            && mob.brain.panic == 0
            && mob.leash.is_none();
        let start = if free && before == 0 && !self.defense.children.is_empty() {
            let mut rng = mob.brain.rng();
            let start = rng.next_bounded(8000) == 0;
            mob.brain.random = rng.state().seed;
            start
        } else {
            false
        };
        let child = (free && (before != 0 || start))
            .then(|| nearest_child(&self.defense.children, mob.id, mob.pose.pos, 6.))
            .flatten();
        let remaining = flower_ticks(before, child.is_some(), start);
        mob.brain.graze_ticks = remaining;
        if (before == 0) != (remaining == 0) {
            let mut payload = mob.id.to_be_bytes().to_vec();
            payload.push(if remaining == 0 { 34 } else { 11 });
            sim.players.broadcast(
                mob.pose.pos,
                64.,
                crate::protocol::Packet {
                    id: crate::armor::ENTITY_EVENT,
                    payload,
                },
            );
        }
        if remaining == 0 {
            return false;
        }
        let child = child.unwrap();
        mob.brain.path.clear();
        mob.brain.target = None;
        mob.face_player(
            crate::mobs::Target {
                id: child.id,
                pos: child.pos,
                eye: child.eyes[1],
                vulnerable: false,
                lures: 0,
                tempt_range: 0.,
                body: Kind::Villager.body(child.pos),
            },
            false,
        );
        true
    }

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

pub(super) fn nearest_child(
    children: &[Child],
    own: i32,
    pos: Point,
    radius: f64,
) -> Option<Child> {
    children
        .iter()
        .copied()
        .filter(|child| child.id != own)
        .filter_map(|child| {
            let distance = pos
                .into_iter()
                .zip(child.pos)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>();
            (distance <= radius * radius).then_some((distance, child))
        })
        .min_by(|(a, first), (b, second)| a.total_cmp(b).then(first.id.cmp(&second.id)))
        .map(|(_, child)| child)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flower_offer_lasts_eighty_ticks_and_stops_for_combat() {
        let mut remaining = flower_ticks(0, true, true);
        assert_eq!(remaining, 80);
        assert_eq!(flower_ticks(remaining, false, false), 0);
        for expected in (0..80).rev() {
            remaining = flower_ticks(remaining, true, false);
            assert_eq!(remaining, expected);
        }
        assert_eq!(flower_ticks(0, true, false), 0);
    }
}

#[test]
fn villagers_sense_illusioners_and_zoglins_at_distinct_radii() -> io::Result<()> {
    for (kind, range) in [(Kind::Illusioner, 144.), (Kind::Zoglin, 100.)] {
        let mob = Mob::new(1, kind, Default::default(), false)?;
        let defense = Defense::observe(&[(mob.pose.chunk(), Arc::new(vec![mob]))]);
        assert_eq!(
            defense.threats.around([0.; 3], 15.).next().unwrap().2,
            range
        );
    }
    Ok(())
}
