//! AxolotlAi activities against the same active snapshot as the fish schools.
use super::*;

impl Schools<'_> {
    fn prey(&self, mob: &Mob) -> Option<Target> {
        let pos = mob.pose.pos;
        let old = mob.brain.prey;
        let candidates = grid(mob.pose.chunk())
            .filter(|&key| self.active(key))
            .filter_map(|key| self.groups.binary_search_by_key(&key, |(k, _)| *k).ok())
            .flat_map(|i| self.groups[i].1.iter());
        candidates
            .filter(|m| {
                if let Some(id) = old {
                    return id == m.id;
                }
                (m.kind.guardian()
                    || m.kind == Kind::Drowned
                    || mob.fish.hunting == 0 && (m.kind.fish() || m.kind.squid()))
                    && m.health > 0.
                    && distance(pos, m.pose.pos) <= 64.
                    && m.immersion(&self.sim.registry, self.block)[0] > 0.
                    && self.visible(mob, m)
            })
            .min_by(|a, b| distance(pos, a.pose.pos).total_cmp(&distance(pos, b.pose.pos)))
            .map(|m| Target {
                id: m.id,
                eye: m.eyes()[1],
                body: m.body(m.pose.pos),
                pos: m.pose.pos,
                vulnerable: m.health > 0.,
                lures: 0,
                tempt_range: 0.,
            })
    }

    pub(super) fn visible(&self, source: &Mob, target: &Mob) -> bool {
        crate::targeting::clear_path(
            &self.sim.registry,
            source.eyes(),
            target.eyes(),
            |[x, y, z]| (self.block)(x, y, z),
        ) == Some(true)
    }

    fn attack_target(&mut self, mob: &mut Mob, select: bool) -> Option<Target> {
        let old = mob.brain.prey;
        let candidate = if mob.brain.mate.is_some() || mob.fish.playing_dead > 0 {
            None
        } else if old.is_some() || select && mob.ticks.wrapping_add(mob.id).rem_euclid(20) == 0 {
            self.prey(mob)
        } else {
            None
        };
        if let Some(target) =
            candidate.filter(|t| t.vulnerable && distance(mob.pose.pos, t.pos) <= 16. * 16.)
        {
            mob.brain.prey = Some(target.id);
            return Some(target);
        }
        if old.is_some() {
            if let Some(dead) = candidate.filter(|t| !t.vulnerable) {
                self.support(mob, dead);
            }
            mob.brain.prey = None;
            mob.fish.hunting = 2400;
            mob.brain.path.clear();
            mob.brain.target = None;
        }
        None
    }

    /// TryFindLiquid uses a six-block search. Inspect nearest faces first
    /// and never route through unavailable cells.
    fn seek_water(&self, [x, y, z]: Cell) -> Option<Point> {
        for radius in 1i32..=6 {
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    for dy in -radius..=1 {
                        if dx.abs().max(dz.abs()).max(dy.abs()) != radius {
                            continue;
                        }
                        let cell = [x + dx, y + dy, z + dz];
                        if self.water(cell) {
                            return Some(center(cell));
                        }
                    }
                }
            }
        }
        None
    }

    pub(super) fn waypoint(
        &self,
        mob: &mut Mob,
        mut goal: Option<Point>,
        select: bool,
    ) -> Option<Point> {
        let pos = mob.pose.pos;
        let brain = &mut mob.brain;
        brain.repath_delay = (brain.repath_delay - 1).max(0);
        if !mob.fish.in_water {
            brain.path.clear();
            if select && brain.repath_delay == 0 {
                brain.target = goal.or_else(|| self.seek_water(cell(pos)));
                brain.repath_delay = 20;
            }
            return goal.or(brain.target);
        }
        while let Some(&node) = brain.path.last() {
            if !self.water(node) {
                brain.path.clear();
                break;
            }
            if distance(pos, center(node)) > 0.25 {
                break;
            }
            brain.path.pop();
        }
        if select && brain.repath_delay == 0 {
            let mut random = brain.rng();
            if goal.is_none() && brain.path.is_empty() {
                goal = self
                    .destination(pos, None, Activity::Swim, &mut random)
                    .map(center);
            }
            if let Some(to) = goal
                && (brain.target.map(cell) != Some(cell(to)) || brain.path.is_empty())
            {
                brain.target = Some(to);
                brain.path = self.route(cell(pos), cell(to));
            }
            brain.random = random.state().seed;
            brain.repath_delay = 10;
        }
        brain.path.last().copied().map(center).or(goal)
    }

    pub(super) fn axolotl(
        &mut self,
        mob: &mut Mob,
        family: Option<(Point, Point)>,
        select: bool,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let water = mob.immersion(&self.sim.registry, self.block)[0] > 0.;
        mob.fish.in_water = water;
        mob.fish.hunting = (mob.fish.hunting - 1).max(0);
        mob.brain.cooldown = (mob.brain.cooldown - 1).max(0);
        if mob.brain.mate.is_some() {
            mob.fish.playing_dead = 0;
        }
        let target = self.attack_target(mob, select);
        if mob.fish.playing_dead > 0 {
            mob.fish.playing_dead -= 1;
            mob.brain.path.clear();
            mob.brain.target = None;
            return (mob.swim_axolotl(None, 0.), false, None);
        }
        let mut goal = family.map(|(to, _)| to);
        let mut pace = if !water {
            0.15
        } else if mob.brain.mate.is_some() {
            0.2
        } else if mob.brain.parent.is_some() {
            0.6
        } else {
            0.5
        };
        if let Some(prey) = target {
            let hit = contact(mob, prey.id);
            let clear = crate::targeting::clear_path(
                &self.sim.registry,
                mob.eyes(),
                [prey.pos[0], prey.eye, prey.pos[2]],
                |[x, y, z]| (self.block)(x, y, z),
            ) == Some(true);
            if clear && hit.in_reach(&prey.body) {
                if mob.brain.cooldown == 0 {
                    self.attacks.push(hit);
                    mob.brain.cooldown = 20;
                }
                mob.brain.path.clear();
                return (mob.swim_axolotl(None, 0.), false, None);
            }
            goal = Some(prey.pos);
            if water {
                pace = 0.6;
            }
        }
        let waypoint = self.waypoint(mob, goal, select);
        (mob.swim_axolotl(waypoint, pace), false, None)
    }

    fn support(&mut self, mob: &Mob, dead: Target) {
        let Some(player) = self
            .groups
            .iter()
            .filter(|(key, _)| self.active(*key))
            .find_map(|(_, group)| group.iter().find(|m| m.id == dead.id))
            .and_then(|victim| victim.attacker)
        else {
            return;
        };
        let area = inflate(mob.body(mob.pose.pos), 20.);
        if self
            .players
            .iter()
            .any(|p| p.id == player && area.intersects_entity(&p.body))
        {
            self.aid.push((contact(mob, player), area));
        }
    }
}

pub(super) fn contact(mob: &Mob, target: i32) -> Strike {
    Strike {
        dimensions: mob.dimensions(),
        source: mob.id,
        kind: mob.kind,
        pose: mob.pose,
        health: mob.health,
        uuid: mob.uuid,
        target,
        damage: mob.melee_damage(),
        burning: false,
        armed: false,
        trial_knockback: false,
        baby_zombie: false,
    }
}
