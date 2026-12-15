//! Bounded six-axis navigation for loaded flight cells. Use the ordinary
//! collision integrator for the last approach and dynamic obstacles.
use super::*;
use std::{cmp::Reverse, collections::BinaryHeap};

impl Flight<'_> {
    pub(super) fn free(&self, [x, y, z]: Cell) -> bool {
        let Some(id) = (self.block)(x, y, z) else {
            return false;
        };
        self.sim
            .registry
            .block_metadata(id)
            .is_some_and(|b| !b.has_fluid && b.collision.is_empty())
            && self.sim.registry.block_state(id).is_some_and(|s| {
                !matches!(
                    s.name.as_str(),
                    "minecraft:fire"
                        | "minecraft:soul_fire"
                        | "minecraft:cocoa"
                        | "minecraft:campfire"
                        | "minecraft:soul_campfire"
                        | "minecraft:powder_snow"
                        | "minecraft:sweet_berry_bush"
                        | "minecraft:cactus"
                )
            })
    }

    pub(super) fn route(&self, start: Cell, goal: Cell) -> Option<Vec<Cell>> {
        let steps = |pos: Cell| (0..3).map(|i| pos[i].abs_diff(goal[i])).sum::<u32>();
        let near = if self.free(goal) { 0 } else { 1 };
        let mut queue = BinaryHeap::from([Reverse((steps(start), 0, start))]);
        let mut via = HashMap::from([(start, start)]);
        let mut best = start;
        for _ in 0..192 {
            let Some(Reverse((_, cost, pos))) = queue.pop() else {
                break;
            };
            if steps(pos) < steps(best) {
                best = pos;
            }
            if steps(best) <= near {
                break;
            }
            for face in 0..6 {
                let next = crate::redstone::offset(pos, face);
                if via.contains_key(&next) || !self.free(next) {
                    continue;
                }
                via.insert(next, pos);
                queue.push(Reverse((2 * cost + 2 + steps(next) * 3, cost + 1, next)));
            }
        }
        if steps(best) > near && (best == start || steps(start) < 16) {
            return None;
        }
        let mut path = Vec::new();
        while best != start {
            path.push(best);
            best = via[&best];
        }
        Some(path)
    }

    pub(super) fn navigate(&self, mob: &mut Mob, target: Point, speed: f32) -> Move {
        let goal = cell(target);
        let start = cell(mob.pose.pos);
        if start == goal || distance(mob.pose.pos, target) < 1. {
            return Some((target, speed));
        }
        let brain = &mut mob.brain;
        brain.repath_delay = (brain.repath_delay - 1).max(0);
        if brain.target.map(cell) != Some(goal) || brain.repath_delay == 0 {
            brain.target = Some(target);
            brain.path = self.route(start, goal).unwrap_or_default();
            brain.repath_delay = 10;
        }
        while let Some(&node) = brain.path.last() {
            let pos = center(node);
            if distance(mob.pose.pos, pos) > 0.20 {
                return Some((pos, speed));
            }
            brain.path.pop();
        }
        (distance(mob.pose.pos, target) < 4.).then_some((target, speed))
    }

    pub(super) fn wander(&self, mob: &mut Mob, random: &mut LegacyRandomSource) -> Move {
        if let Some(point) = mob.bee.wander {
            mob.brain.cooldown -= 1;
            if mob.brain.cooldown > 0 && distance(mob.pose.pos, point) > 0.5 {
                return self.navigate(mob, point, 1.);
            }
            mob.bee.wander = None;
        }
        if mob.ticks.wrapping_add(mob.id) & 1 != 0 || random.next_bounded(10) != 0 {
            return None;
        }
        let [x, y, z] = cell(mob.pose.pos);
        for _ in 0..10 {
            let hope = [
                x + random.next_int_inclusive(-8, 8),
                y + random.next_int_inclusive(-4, 4),
                z + random.next_int_inclusive(-8, 8),
            ];
            if !self.free(hope) {
                continue;
            }
            let point = center(hope);
            mob.bee.wander = Some(point);
            mob.brain.cooldown = 100;
            return self.navigate(mob, point, 1.);
        }
        None
    }
}
