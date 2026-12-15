//! Additional Zombie target goals share the owner-local combat snapshot.
//! A zombie never acquires through a hidden chunk or pursues a stale ID.
use super::*;

impl Pack<'_> {
    pub(super) fn infects(&self, source: &mut Mob) -> bool {
        if !matches!(
            source.kind,
            Kind::Zombie | Kind::ZombieVillager | Kind::Drowned | Kind::Husk
        ) {
            return false;
        }
        let chance = self
            .sim
            .zombie_villager_infection_chance
            .unwrap_or_else(|| match self.sim.difficulty() {
                Difficulty::Hard => 100.,
                Difficulty::Normal => 50.,
                _ => 0.,
            });
        let mut rng = source.brain.rng();
        let roll = rng.next_double() * 100.;
        source.brain.random = rng.state().seed;
        roll < chance
    }

    pub(in crate::play::world::mobs) fn resident_target(&self, mob: &mut Mob) -> Option<Target> {
        const RANGE: f64 = 35.;
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        let current = mob.brain.prey;
        let mob_id = |id: i32| (FIRST_ID..END_ID).contains(&id);
        let hurt_by = if select && mob.hurt_ticks >= 8 {
            mob.attacker
        } else {
            None
        };
        if hurt_by.is_some_and(|id| !mob_id(id))
            || hurt_by.is_none() && current.is_some_and(|id| !mob_id(id))
            || !select && current.is_none()
        {
            return None;
        }
        let mut rng = mob.brain.rng();
        let visible = |to| {
            crate::targeting::clear_path(&self.sim.registry, mob.eyes(), to, |[x, y, z]| {
                (self.block)(x, y, z)
            }) == Some(true)
        };
        // Let select_prey consume the same draw when the higher-priority
        // player goal can start. A new player can supersede village prey.
        if select
            && hurt_by.is_none()
            && rng.next_bounded(5) == 0
            && self.players.iter().any(|p| {
                p.vulnerable
                    && self.local(*p)
                    && distance(mob.pose.pos, p.pos) <= RANGE * RANGE
                    && visible([p.pos[0], p.eye, p.pos[2]])
            })
        {
            return None;
        }
        let seek = select && current.is_none();
        let villagers =
            seek && self.sim.zombie_aggressive_towards_villager && rng.next_bounded(5) == 0;
        let golems = seek && rng.next_bounded(5) == 0;
        if !villagers && !golems && current.is_none() && hurt_by.is_none() {
            return None;
        }
        let teams = self.sim.clock.teams();
        let team = teams.by_member(&format_uuid(mob.uuid));
        let origin = mob.pose.chunk();
        let mut best = None;
        for key in
            (-3..=3).flat_map(|z| (-3..=3).map(move |x| ChunkPos::new(origin.x + x, origin.z + z)))
        {
            let Ok(index) = self.groups.binary_search_by_key(&key, |(key, _)| *key) else {
                continue;
            };
            if !self
                .live
                .chunk_state(key)
                .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            for other in self.groups[index].1.iter() {
                if !matches!(other.kind, Kind::Villager | Kind::IronGolem) || other.health <= 0. {
                    continue;
                }
                let priority = if hurt_by == Some(other.id) {
                    0
                } else if current == Some(other.id) {
                    1
                } else if villagers && other.kind == Kind::Villager {
                    2
                } else if golems && other.kind == Kind::IronGolem {
                    3
                } else {
                    continue;
                };
                let d = distance(mob.pose.pos, other.pose.pos);
                if d > RANGE * RANGE
                    || best.is_some_and(|(rank, dist, _)| {
                        rank < priority || rank == priority && dist <= d
                    })
                    || team.is_some_and(|ours| {
                        teams
                            .by_member(&format_uuid(other.uuid))
                            .is_some_and(|theirs| std::ptr::eq(ours, theirs))
                    })
                    || priority == 3 && !visible(other.eyes())
                {
                    continue;
                }
                best = Some((priority, d, candidate(other)));
            }
        }
        let (rank, _, target) = best?;
        if current != Some(target.id) {
            stop(mob);
            mob.brain.random = rng.state().seed;
            mob.brain.prey = Some(target.id);
            mob.brain.retaliating = rank == 0;
        }
        Some(target)
    }
}
