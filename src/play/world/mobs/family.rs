//! FollowParentGoal uses the nearest adult of the same class, irrespective
//! of lineage. Keep this tick's owner snapshots while the groups are moved.
use super::*;

type Point = [f64; 3];

#[derive(Default)]
pub(super) struct Parents {
    nearby: HashMap<ChunkPos, Arc<Vec<Mob>>>,
    adults: nearby::Cells<(ChunkPos, usize)>,
    max_radius: f64,
    by_id: HashMap<i32, (ChunkPos, usize)>,
}

// Both initial admission (an inflated AABB) and continuation (<=16
// blocks) fit within the baby's chunk and its immediate neighbors.
fn neighbors(pos: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (-1..=1).flat_map(move |z| (-1..=1).map(move |x| ChunkPos::new(pos.x + x, pos.z + z)))
}

fn distance_sq(a: Point, b: Point) -> f64 {
    let [dx, dy, dz] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    dx * dx + dy * dy + dz * dz
}

// Moonrise EntityLookup traverses 32x32 regions, chunks, then Y slices.
// Equal distances select the last matching entity in that traversal.
fn order(mob: &Mob) -> (i32, i32, i32, i32, i32) {
    let pos = mob.pose.chunk();
    (
        pos.z >> 5,
        pos.x >> 5,
        pos.z,
        pos.x,
        (mob.pose.pos[1].floor() as i32) >> 4,
    )
}

impl Parents {
    pub(super) fn collect(groups: &[(ChunkPos, Arc<Vec<Mob>>)], live: &TickWorld) -> Self {
        Self::index(groups, |pos| {
            live.tick_readiness(pos)
                .is_some_and(|state| state.status == FullChunkStatus::EntityTicking)
        })
    }

    fn index(groups: &[(ChunkPos, Arc<Vec<Mob>>)], ticking: impl Fn(ChunkPos) -> bool) -> Self {
        // Allocate nothing when there are no active babies. Index adults
        // once per nearby chunk, never copying their brains or paths.
        let mut parents = Self::default();
        for (pos, group) in groups {
            if !group.iter().any(|m| m.health > 0. && m.baby()) || !ticking(*pos) {
                continue;
            }
            for cell in neighbors(*pos) {
                let Ok(i) = groups.binary_search_by_key(&cell, |(key, _)| *key) else {
                    continue;
                };
                let std::collections::hash_map::Entry::Vacant(slot) = parents.nearby.entry(cell)
                else {
                    continue;
                };
                if !ticking(cell) {
                    continue;
                }
                let group = &groups[i].1;

                for (index, mob) in group.iter().enumerate() {
                    if mob.kind.farm_animal() && !mob.baby() {
                        parents.by_id.insert(mob.id, (cell, index));
                        parents.max_radius = parents.max_radius.max(mob.dimensions()[0] * 0.5);
                        parents.adults.insert(mob.pose.pos, (cell, index));
                    }
                }
                slot.insert(group.clone());
            }
        }
        parents
    }

    fn closest(&self, baby: &Mob) -> Option<&Mob> {
        let mut bounds = baby.body(baby.pose.pos);
        for (axis, radius) in [8., 4., 8.].into_iter().enumerate() {
            bounds.min[axis] -= radius;
            bounds.max[axis] += radius;
        }
        let mut closest: Option<&Mob> = None;
        let mut best = f64::INFINITY;
        let mut last_index = 0;
        let origin = baby.pose.chunk();
        let radius = 8. + baby.dimensions()[0] * 0.5 + self.max_radius;
        for &(cell, index) in self.adults.around(baby.pose.pos, radius) {
            if cell.x.abs_diff(origin.x) > 1 || cell.z.abs_diff(origin.z) > 1 {
                continue;
            }
            let adult = &self.nearby[&cell][index];
            if adult.kind != baby.kind || !bounds.intersects_entity(&adult.body(adult.pose.pos)) {
                continue;
            }
            let d = distance_sq(baby.pose.pos, adult.pose.pos);
            // The closest adult is selected before testing distance.
            // A closer one disqualifies every more distant candidate.
            if d < 9. {
                return None;
            }
            if d < best
                || d == best
                    && closest.is_some_and(|old| (order(adult), index) >= (order(old), last_index))
            {
                best = d;
                closest = Some(adult);
                last_index = index;
            }
        }
        closest
    }

    /// Return a new navigation request only on Goal.tick's moveTo calls.
    /// The caller keeps following the previous path between those calls.
    pub(super) fn follow(&self, mob: &mut Mob) -> Option<(Point, Point)> {
        if !mob.baby() {
            mob.brain.parent = None;
            mob.brain.parent_delay = 0;
            return None;
        }
        if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0 {
            return None;
        }
        let current = mob.brain.parent.and_then(|id| {
            let &(cell, index) = self.by_id.get(&id)?;
            let adult = &self.nearby.get(&cell)?[index];
            (adult.kind == mob.kind
                && adult.health > 0.
                && (9.0..=256.0).contains(&distance_sq(mob.pose.pos, adult.pose.pos)))
            .then_some(adult)
        });
        let adult = if let Some(adult) = current {
            mob.brain.parent_delay -= 1;
            if mob.brain.parent_delay > 0 {
                return None;
            }
            adult
        } else {
            mob.brain.parent = None;
            mob.brain.parent_delay = 0;
            let adult = self.closest(mob)?;
            mob.brain.parent = Some(adult.id);
            adult
        };
        // Goal.adjustedTickDelay(10) is five full selector ticks.
        mob.brain.parent_delay = 5;
        Some((adult.pose.pos, adult.eyes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cow(id: i32, x: f64) -> Mob {
        let pose = EntityPose {
            pos: [x, 64., 8.],
            ..Default::default()
        };
        Mob::new(id, Kind::Cow, pose, false).unwrap()
    }

    #[test]
    fn follow_parent_crosses_active_seams_and_refreshes_every_five_selector_ticks() {
        let mut child = cow(1, 15.);
        child.age = -1200;
        child.ticks = 1;
        let west = child.pose.chunk();
        let east = ChunkPos::new(1, 0);
        let family = |baby: &Mob, x, active| {
            let groups = [
                (west, Arc::new(vec![baby.clone()])),
                (east, Arc::new(vec![cow(2, x)])),
            ];
            Parents::index(&groups, |cell| cell == west || active)
        };
        assert!(family(&child, 18., false).follow(&mut child).is_none());
        // The adult intersects the expanded box even with center >8 blocks away.
        assert!(family(&child, 23.7, true).follow(&mut child).is_none());
        let first = family(&child, 23.5, true).follow(&mut child).unwrap();
        assert_eq!(first.1, cow(2, 23.5).eyes());
        for tick in 2..=10 {
            child.ticks = tick;
            assert!(family(&child, 31., true).follow(&mut child).is_none());
            assert_eq!(child.brain.parent, Some(2));
        }
        child.ticks = 11;
        assert_eq!(
            family(&child, 31., true).follow(&mut child).unwrap().0[0],
            31.
        );
        child.ticks = 13;
        assert!(family(&child, 31.01, true).follow(&mut child).is_none());
        assert_eq!(child.brain.parent, None);
        assert!(family(&child, 18., true).follow(&mut child).is_some());
        child.age = 0;
        assert!(family(&child, 18., true).follow(&mut child).is_none());
        assert_eq!(child.brain.parent, None);
    }

    #[test]
    fn follow_parent_uses_last_equal_adult_but_stays_near_a_closer_one() {
        let mut baby = cow(1, 8.);
        baby.age = -1000;
        let mut sheep = cow(2, 7.);
        sheep.kind = Kind::Sheep;
        let mut above = cow(3, 8.);
        above.pose.pos[1] += 4.71;
        let mut calf = cow(4, 8.);
        calf.age = -100;
        let group = vec![baby.clone(), sheep, above, calf, cow(5, 11.), cow(6, 5.)];
        let cell = baby.pose.chunk();
        let parents = Parents::index(&[(cell, Arc::new(group))], |_| true);
        assert_eq!(parents.follow(&mut baby).unwrap().0[0], 5.);
        baby.pose.pos[0] -= 0.1;
        assert!(parents.follow(&mut baby).is_none());
        assert_eq!(baby.brain.parent, None);
    }
}
