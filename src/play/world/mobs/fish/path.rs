//! Short water-only paths. Seek around a submerged obstruction without
//! asking another owner for terrain or following a leader onto dry land.
use super::*;
use std::{cmp::Reverse, collections::BinaryHeap};

impl Schools<'_> {
    pub(super) fn water(&self, [x, y, z]: Cell) -> bool {
        let Some(meta) = (self.block)(x, y, z).and_then(|id| self.sim.registry.block_metadata(id))
        else {
            return false;
        };
        meta.collision.is_empty()
            && matches!(
                self.sim.registry.fluid_properties(meta),
                Ok(Some(("water", _)))
            )
    }

    pub(super) fn route(&self, start: Cell, goal: Cell) -> Vec<Cell> {
        let remaining = |p: Cell| (0..3).map(|i| goal[i].abs_diff(p[i])).sum::<u32>();
        let mut open = BinaryHeap::from([Reverse((remaining(start), 0u32, start))]);
        let mut via = HashMap::from([(start, start)]);
        let mut best = start;
        for _ in 0..128 {
            let Some(Reverse((_, cost, p))) = open.pop() else {
                break;
            };
            if remaining(p) < remaining(best) {
                best = p;
                if p == goal {
                    break;
                }
            }
            if cost >= 24 {
                continue;
            }
            for axis in [1, 2, 0] {
                for step in [-1, 1] {
                    let mut next = p;
                    next[axis] += step;
                    if !via.contains_key(&next) && self.water(next) {
                        via.insert(next, p);
                        open.push(Reverse((cost + 1 + remaining(next), cost + 1, next)));
                    }
                }
            }
        }
        let mut path = Vec::new();
        while best != start {
            path.push(best);
            best = via[&best];
        }
        path
    }

    pub(super) fn destination(
        &self,
        pos: Point,
        away: Option<Point>,
        activity: Activity,
        rng: &mut impl RandomSource,
    ) -> Option<Cell> {
        let (width, height) = match activity {
            Activity::Panic => (5, 4),
            Activity::Avoid => (16, 7),
            _ => (10, 7),
        };
        let [x, y, z] = cell(pos);
        for _ in 0..10 {
            let point = [
                x + rng.next_int_inclusive(-width, width),
                y + rng.next_int_inclusive(-height, height),
                z + rng.next_int_inclusive(-width, width),
            ];
            if distance(pos, center(point)) >= 1.
                && !away.is_some_and(|p| distance(center(point), p) < distance(pos, p))
                && self.water(point)
            {
                return Some(point);
            }
        }
        None
    }

    pub(super) fn navigate(
        &self,
        mob: &mut Mob,
        leader: Option<Point>,
        select: bool,
    ) -> (Option<Point>, f32) {
        let pos = mob.pose.pos;
        let brain = &mut mob.brain;
        brain.repath_delay = (brain.repath_delay - 1).max(0);
        brain.cooldown = (brain.cooldown - 1).max(0);
        while let Some(&waypoint) = brain.path.last() {
            if !self.water(waypoint) || brain.cooldown == 0 {
                brain.path.clear();
                break;
            }
            if distance(pos, center(waypoint)) > 0.25 {
                break;
            }
            brain.path.pop();
            brain.cooldown = 100;
        }
        let near = self
            .players
            .iter()
            .filter(|p| self.local_player(p) && distance(pos, p.pos) <= 64.)
            .min_by(|a, b| distance(pos, a.pos).total_cmp(&distance(pos, b.pos)))
            .map(|p| p.pos);
        let prior = mob.fish.activity;
        let mut rng = brain.rng();
        let mut activity = prior;
        if select {
            activity = if mob.hurt_ticks > 0
                || mob.fire_ticks > 0
                || mob.frozen > 0
                || (prior == Activity::Panic && !brain.path.is_empty())
            {
                Activity::Panic
            } else if near.is_some() || (prior == Activity::Avoid && !brain.path.is_empty()) {
                Activity::Avoid
            } else if leader.is_some() {
                Activity::Follow
            } else if prior == Activity::Swim && !brain.path.is_empty()
                || brain.no_action_time < 100 && rng.next_bounded(20) == 0
            {
                Activity::Swim
            } else {
                Activity::Idle
            };
            if prior != activity {
                brain.path.clear();
                brain.target = None;
                brain.repath_delay = 0;
            }
            if activity != Activity::Idle
                && brain.repath_delay == 0
                && (brain.path.is_empty() || activity == Activity::Follow)
            {
                let goal = if activity == Activity::Follow {
                    leader.map(cell)
                } else {
                    self.destination(pos, near, activity, &mut rng)
                };
                if let Some(goal) = goal {
                    if brain.path.is_empty() || brain.target.map(cell) != Some(goal) {
                        brain.target = Some(center(goal));
                        brain.path = self.route(cell(pos), goal);
                        brain.cooldown = 100;
                    }
                }
                brain.repath_delay = 10;
            }
        }
        brain.random = rng.state().seed;
        mob.fish.activity = activity;
        let pace = match activity {
            Activity::Panic => 1.25,
            Activity::Avoid if near.is_some_and(|p| distance(pos, p) < 49.) => 1.4,
            Activity::Avoid => 1.6,
            _ => 1.,
        };
        (brain.path.last().copied().map(center), pace)
    }
}
