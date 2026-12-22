//! AxolotlAi activities against the same active snapshot as the fish schools.
use super::*;
use crate::world_subsystems::pathfinder::{AmphibiousNodeEvaluator, PathType};
use std::{cmp::Reverse, collections::BinaryHeap};

fn amphibious_route(start: Cell, goal: Cell, terrain: impl Fn(Cell) -> PathType) -> Vec<Cell> {
    let remaining = |p: Cell| (0..3).map(|i| goal[i].abs_diff(p[i])).sum::<u32>();
    let mut open = BinaryHeap::from([Reverse((remaining(start), 0, start))]);
    // Terrain preference scores the queue without reducing the walking budget.
    let mut best = HashMap::from([(start, (0, 0, start))]);
    let mut closest = start;
    for _ in 0..256 {
        let Some(Reverse((_, cost, node))) = open.pop() else {
            break;
        };
        let (known, walked, _) = best[&node];
        if cost != known {
            continue;
        }
        if remaining(node) < remaining(closest) {
            closest = node;
        }
        if node == goal {
            break;
        }
        if walked == 24 {
            continue;
        }
        let mut visit = |next: Cell, kind: PathType| {
            let malus = AmphibiousNodeEvaluator::terrain_malus(kind);
            if malus < 0. {
                return;
            }
            let score = cost + 1 + malus as u32;
            if best.get(&next).is_some_and(|(old, _, _)| *old <= score) {
                return;
            }
            best.insert(next, (score, walked + 1, node));
            open.push(Reverse((score + remaining(next), score, next)));
        };
        let [x, y, z] = node;
        // Canvas's evaluator only adds vertical neighbors of type WATER.
        for dy in [-1, 1] {
            let next = [x, y + dy, z];
            if terrain(next) == PathType::Water {
                visit(next, PathType::Water);
            }
        }
        for (dx, dz) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
            let next = [x + dx, y, z + dz];
            let kind = terrain(next);
            match kind {
                PathType::Water | PathType::WaterBorder | PathType::Walkable => visit(next, kind),
                PathType::Blocked if terrain([x, y + 1, z]) != PathType::Blocked => {
                    let up = [next[0], y + 1, next[2]];
                    if terrain(up) == PathType::Walkable {
                        visit(up, PathType::Walkable);
                    }
                }
                PathType::Open => {
                    let down = [next[0], y - 1, next[2]];
                    let floor = terrain(down);
                    if matches!(
                        floor,
                        PathType::Water | PathType::WaterBorder | PathType::Walkable
                    ) {
                        visit(down, floor);
                    }
                }
                _ => {}
            }
        }
    }
    let mut path = Vec::new();
    while closest != start {
        path.push(closest);
        closest = best[&closest].2;
    }
    path
}

fn amphibious_type(pos @ [x, y, z]: Cell, raw: impl Fn(Cell) -> Option<PathType>) -> PathType {
    match raw(pos) {
        Some(PathType::Water) => {
            AmphibiousNodeEvaluator::water_type(pos, |node| raw(node).unwrap_or(PathType::Blocked))
        }
        Some(PathType::Open) if raw([x, y - 1, z]) == Some(PathType::Blocked) => PathType::Walkable,
        kind => kind.unwrap_or(PathType::Blocked),
    }
}

fn amphibious_point([x, y, z]: Cell, kind: PathType) -> Point {
    [
        f64::from(x) + 0.5,
        f64::from(y) + if kind == PathType::Walkable { 0. } else { 0.5 },
        f64::from(z) + 0.5,
    ]
}

fn nearest_prey<'a>(
    mob: &Mob,
    teams: &crate::play::time::teams::Teams,
    candidates: impl Iterator<Item = &'a Mob>,
    in_water_and_visible: impl Fn(&Mob) -> bool,
) -> Option<Target> {
    let pos = mob.pose.pos;
    let old = mob.brain.prey;
    let enemy = hunt::opponents(teams, mob);
    candidates
        .filter(|m| {
            if let Some(id) = old {
                // Keep dead prey visible to the support callback.
                return id == m.id && enemy(m);
            }
            (m.kind.guardian()
                || m.kind == Kind::Drowned
                || mob.fish.hunting == 0 && (m.kind.fish() || m.kind.squid()))
                && m.health > 0.
                && distance(pos, m.pose.pos) <= 64.
                && enemy(m)
                && in_water_and_visible(m)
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

impl Schools<'_> {
    fn amphibious_type(&self, pos: Cell) -> PathType {
        amphibious_type(pos, |at @ [x, y, z]| {
            let id = (self.block)(x, y, z)?;
            let meta = self.sim.registry.block_metadata(id)?;
            let name = self.sim.registry.block_state(id)?.name.as_str();
            Some(if self.water(at) {
                PathType::Water
            } else if meta.has_fluid {
                PathType::Lava
            } else if matches!(
                name,
                "minecraft:fire" | "minecraft:soul_fire" | "minecraft:magma_block"
            ) {
                PathType::Fire
            } else if matches!(
                name,
                "minecraft:cactus" | "minecraft:sweet_berry_bush" | "minecraft:wither_rose"
            ) {
                PathType::Damaging
            } else if meta.collision.is_empty() {
                PathType::Open
            } else {
                PathType::Blocked
            })
        })
    }

    fn prey(&self, mob: &Mob) -> Option<Target> {
        let candidates = grid(mob.pose.chunk())
            .filter(|&key| self.active(key))
            .filter_map(|key| self.groups.binary_search_by_key(&key, |(k, _)| *k).ok())
            .flat_map(|i| self.groups[i].1.iter());
        nearest_prey(mob, &self.sim.clock.teams(), candidates, |m| {
            m.immersion(&self.sim.registry, self.block)[0] > 0. && self.visible(mob, m)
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
        while let Some(&node) = brain.path.last() {
            let kind = self.amphibious_type(node);
            if !matches!(
                kind,
                PathType::Water | PathType::WaterBorder | PathType::Walkable
            ) {
                brain.path.clear();
                break;
            }
            if distance(pos, amphibious_point(node, kind)) > 0.25 {
                break;
            }
            brain.path.pop();
        }
        if select && brain.repath_delay == 0 {
            let mut random = brain.rng();
            if goal.is_none() && brain.path.is_empty() {
                goal = if mob.fish.in_water {
                    self.destination(pos, None, Activity::Swim, &mut random)
                        .map(center)
                } else {
                    self.seek_water(cell(pos))
                };
            }
            if let Some(to) = goal
                && (brain.target.map(cell) != Some(cell(to)) || brain.path.is_empty())
            {
                brain.target = Some(to);
                brain.path = amphibious_route(cell(pos), cell(to), |at| self.amphibious_type(at));
            }
            brain.random = random.state().seed;
            brain.repath_delay = 10;
        }
        brain
            .path
            .last()
            .copied()
            .map(|at| amphibious_point(at, self.amphibious_type(at)))
            .or(goal.filter(|&to| cell(pos) == cell(to)))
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
        let jump = !water
            && mob.pose.grounded
            && waypoint.is_some_and(|to| cell(to)[1] > cell(mob.pose.pos)[1]);
        (mob.swim_axolotl(waypoint, pace), jump, None)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axolotl_checks_alliance_before_ranking_and_retaining_prey() -> io::Result<()> {
        use crate::play::operators::format_uuid;
        use crate::play::time::teams::{TeamAction, Teams};
        let mut teams = Teams::default();
        let mut hunter = Mob::new(1, Kind::Axolotl, Default::default(), false)?;
        let mut ally = Mob::new(2, Kind::Cod, Default::default(), false)?;
        let mut fish = Mob::new(3, Kind::Cod, Default::default(), false)?;
        ally.pose.pos[0] = 1.;
        fish.pose.pos[0] = 2.;
        teams.apply(TeamAction::Add("blue".into(), None))?;
        for uuid in [hunter.uuid, ally.uuid] {
            teams.apply(TeamAction::Join("blue".into(), format_uuid(uuid)))?;
        }
        let nearby = [&ally, &fish];
        let prey = nearest_prey(&hunter, &teams, nearby.into_iter(), |_| true).unwrap();
        assert_eq!(prey.id, fish.id);
        hunter.brain.prey = Some(prey.id);
        teams.apply(TeamAction::Join("blue".into(), format_uuid(fish.uuid)))?;
        assert!(nearest_prey(&hunter, &teams, nearby.into_iter(), |_| true).is_none());
        Ok(())
    }

    #[test]
    fn axolotl_route_prefers_open_water_over_dry_and_shore_shortcuts() {
        let terrain = |pos| {
            amphibious_type(pos, |[x, y, z]| {
                Some(match (x, y, z) {
                    (0..=4, 0, 0) | (1..=3, 0..=2, 1) => PathType::Blocked,
                    (1..=3, 1, 0) => PathType::Open,
                    (0..=4, 1, 2..=4) | (0 | 4, 1, 0..=1) => PathType::Water,
                    _ => PathType::Open,
                })
            })
        };
        assert_eq!(terrain([2, 1, 0]), PathType::Walkable);
        assert_eq!(terrain([2, 1, 2]), PathType::WaterBorder);
        assert_eq!(terrain([2, 1, 3]), PathType::Water);

        let goal = [4, 1, 0];
        let path = amphibious_route([0, 1, 0], goal, terrain);
        assert_eq!(path.first(), Some(&goal));
        assert!(path.contains(&[2, 1, 3]), "{path:?}");
        assert!(path.iter().all(|&node| terrain(node) != PathType::Walkable));
    }

    #[test]
    fn axolotl_route_crosses_a_walkable_shore_when_water_is_disconnected() {
        let terrain = |pos| {
            amphibious_type(pos, |[x, y, z]| match (x, y, z) {
                (0..=2, 0, 0) => Some(PathType::Blocked),
                (0 | 2, 1, 0) => Some(PathType::Water),
                (1, 1, 0) => Some(PathType::Open),
                _ => None,
            })
        };
        assert_eq!(
            amphibious_route([0, 1, 0], [2, 1, 0], terrain),
            [[2, 1, 0], [1, 1, 0]]
        );
        assert_eq!(
            amphibious_point([1, 1, 0], terrain([1, 1, 0])),
            [1.5, 1., 0.5]
        );
    }
}
