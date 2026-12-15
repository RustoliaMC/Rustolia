//! LlamaFollowCaravanGoal. Keep one tail per leader while processing an
//! immutable owner snapshot. New joins are visible to later goals this tick.
use super::*;
use crate::mobs::TargetReason;
use crate::play::operators::format_uuid;
use crate::registry::CollisionBox;

#[derive(Default)]
pub(in crate::play::world::mobs) struct Caravans {
    members: Vec<(i32, Point, CollisionBox)>,
    heads: HashMap<i32, i32>,
    tails: HashMap<i32, i32>,
    leashed: std::collections::HashSet<i32>,
}

impl Caravans {
    fn load(&mut self, pack: &Pack<'_>) {
        for (key, group) in pack.groups {
            if !pack.live.owns(*key)
                || !pack
                    .live
                    .chunk_state(*key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            for m in group.iter().filter(|m| m.kind.llama() && m.health > 0.) {
                self.members.push((m.id, m.pose.pos, m.body(m.pose.pos)));
                if m.has_leash() {
                    self.leashed.insert(m.id);
                } else if m.passenger().is_none()
                    && let Some(head) = m.brain.caravan
                    && let std::collections::hash_map::Entry::Vacant(entry) = self.tails.entry(head)
                {
                    self.heads.insert(m.id, head);
                    entry.insert(m.id);
                }
            }
        }
    }

    fn tethered(&self, mut head: i32) -> bool {
        for _ in 0..=8 {
            if self.leashed.contains(&head) {
                return true;
            }
            let Some(&next) = self.heads.get(&head) else {
                return false;
            };
            head = next;
        }
        false
    }

    fn closest(&self, mob: &Mob) -> Option<i32> {
        let mut area = mob.body(mob.pose.pos);
        for (axis, delta) in [9., 4., 9.].into_iter().enumerate() {
            area.min[axis] -= delta;
            area.max[axis] += delta;
        }
        for followers in [true, false] {
            let mut best = None;
            let mut limit = f64::MAX;
            for &(id, pos, body) in &self.members {
                if id == mob.id
                    || self.tails.contains_key(&id)
                    || !(if followers {
                        self.heads.contains_key(&id)
                    } else {
                        self.leashed.contains(&id)
                    })
                    || !area.intersects_entity(&body)
                {
                    continue;
                }
                let d = distance(mob.pose.pos, pos);
                if d <= limit {
                    best = Some(id);
                    limit = d;
                }
            }
            if let Some(head) = best {
                return (limit >= 4. && self.tethered(head)).then_some(head);
            }
        }
        None
    }

    fn stop(&mut self, mob: &mut Mob) -> Option<(Point, Point)> {
        if let Some(head) = self.heads.remove(&mob.id) {
            self.tails.remove(&head);
        }
        if mob.brain.caravan.take().is_some() {
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.caravan_speed = 2.1;
            mob.brain.caravan_wait = 0;
        }
        None
    }

    pub(in crate::play::world::mobs) fn follow(
        &mut self,
        pack: &Pack<'_>,
        mob: &mut Mob,
    ) -> Option<(Point, Point)> {
        if self.members.is_empty() {
            self.load(pack);
        }
        if mob.has_leash()
            || mob.passenger().is_some()
            || (mob.kind == Kind::TraderLlama && mob.brain.panic > 0)
        {
            return self.stop(mob);
        }
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        let head = if let Some(head) = mob.brain.caravan {
            if self.heads.get(&mob.id) != Some(&head) || !self.tethered(head) {
                return self.stop(mob);
            }
            head
        } else {
            if !select {
                return None;
            }
            let head = self.closest(mob)?;
            self.heads.insert(mob.id, head);
            self.tails.insert(head, mob.id);
            mob.brain.caravan = Some(head);
            mob.brain.caravan_speed = f64::from(2.1f32);
            mob.brain.path.clear();
            mob.brain.target = None;
            head
        };
        let Some(&(_, pos, _)) = self.members.iter().find(|(id, ..)| *id == head) else {
            return self.stop(mob);
        };
        let gap = distance(mob.pose.pos, pos);
        if select {
            if gap > 676. && mob.brain.caravan_speed <= 3. {
                mob.brain.caravan_speed *= 1.2;
                mob.brain.caravan_wait = 20;
            } else if gap > 676. && mob.brain.caravan_wait == 0 {
                return self.stop(mob);
            } else {
                mob.brain.caravan_wait = mob.brain.caravan_wait.saturating_sub(1);
            }
        }
        let scale = if gap <= 4. { 0. } else { 1. - 2. / gap.sqrt() };
        let start = mob.pose.pos;
        Some((
            std::array::from_fn(|i| start[i] + (pos[i] - start[i]) * scale),
            pos,
        ))
    }
}

impl Pack<'_> {
    pub(in crate::play::world::mobs) fn llama_target(&self, mob: &mut Mob) -> Option<Target> {
        let previous = mob.brain.prey;
        let trader = mob.kind == Kind::TraderLlama;
        let mut priority = None;
        if mob.brain.llama_hurt != mob.damage_sequence {
            mob.brain.llama_hurt = mob.damage_sequence;
            priority = mob
                .attacker
                .map(|id| (id, TargetReason::TargetAttackedEntity));
        }
        if trader
            && priority.is_none()
            && let Some(link) = mob.leash
            && let Some((sequence, attacker)) = self
                .sim
                .holder_mob(mob.pose.chunk(), link, |owner| {
                    (owner.kind == Kind::WanderingTrader)
                        .then_some((owner.damage_sequence, owner.attacker))
                })
                .flatten()
            && mob.brain.trader_hurt != sequence
        {
            mob.brain.trader_hurt = sequence;
            priority = attacker.map(|id| (id, TargetReason::TargetAttackedOwner));
        }
        let requested = priority.map(|(id, _)| id).or(previous);
        let mut wolf = false;
        let mut zombie = false;
        let mut illager = false;
        if requested.is_none() {
            if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
                return None;
            }
            let mut rng = mob.brain.rng();
            wolf = rng.next_bounded(8) == 0;
            zombie = trader && rng.next_bounded(5) == 0;
            illager = trader && rng.next_bounded(5) == 0;
            mob.brain.random = rng.state().seed;
            if !wolf && !zombie && !illager {
                return None;
            }
        }
        let range = mob.follow_range().powi(2);
        let teams = self.sim.clock.teams();
        let team = teams.by_member(&format_uuid(mob.uuid));
        let mut limit = range;
        let mut best = None;
        if let Some(id) = requested
            && let Some(target) = self
                .players
                .iter()
                .copied()
                .find(|p| p.id == id && p.vulnerable && self.local(*p))
            && distance(mob.pose.pos, target.pos) <= range
        {
            best = Some((target, self.observed(mob, target)));
        }
        for (key, group) in self.groups {
            if best.is_some() && requested.is_some() {
                break;
            }
            if !self.live.owns(*key)
                || !self
                    .live
                    .chunk_state(*key)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking)
            {
                continue;
            }
            for other in group.iter() {
                if other.id == mob.id
                    || other.health <= 0.
                    || other.invulnerable
                    || requested.is_some_and(|id| id != other.id)
                {
                    continue;
                }
                let d = distance(mob.pose.pos, other.pose.pos);
                if d > limit {
                    continue;
                }
                if requested.is_none() {
                    let eligible = match other.kind {
                        Kind::Wolf => wolf && other.wolf.owner.is_none() && d <= range / 16.,
                        Kind::Zombie | Kind::Husk | Kind::ZombieVillager | Kind::Drowned => zombie,
                        Kind::Evoker | Kind::Vindicator | Kind::Pillager => illager,
                        _ => false,
                    };
                    if !eligible
                        || (other.pose.pos[1] - mob.pose.pos[1]).abs() > 4. + mob.dimensions()[1]
                    {
                        continue;
                    }
                }
                if team.is_some_and(|a| {
                    teams
                        .by_member(&format_uuid(other.uuid))
                        .is_some_and(|b| std::ptr::eq(a, b))
                }) {
                    continue;
                }
                let target = super::combat::candidate(other);
                let visible = self.observed(mob, target);
                if !visible && requested.is_none() && other.kind != Kind::Wolf {
                    continue;
                }
                best = Some((target, visible));
                limit = d;
            }
        }
        if best.is_some_and(|(_, visible)| !visible) {
            mob.brain.unseen_ticks = mob.brain.unseen_ticks.saturating_add(1);
            if mob.brain.unseen_ticks > 60 {
                best = None;
            }
        } else {
            mob.brain.unseen_ticks = 0;
        }
        mob.brain.prey = best.map(|(p, _)| p.id);
        if previous != mob.brain.prey || priority.is_some() {
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.ranged_visible = 0;
            mob.brain.ranged_wait = 0;
            mob.brain.retaliating = priority
                .is_some_and(|(_, reason)| matches!(reason, TargetReason::TargetAttackedEntity))
                && best.is_some();
            mob.brain.acquisition_reason =
                best.map(|_| priority.map_or(TargetReason::ClosestEntity, |(_, r)| r));
        }
        best.map(|(p, _)| p)
    }
}
