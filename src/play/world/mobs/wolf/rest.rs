//! MoveToBlockGoal visits alternating offsets around each square perimeter.
//! Never acquire tickets or read a neighboring region for a resting place.
use super::*;
type Pos = [i32; 3];

fn offsets(start: i32, radius: i32) -> impl Iterator<Item = i32> {
    std::iter::successors(Some(start), |&n| Some(if n > 0 { -n } else { 1 - n }))
        .take_while(move |&n| n <= radius)
}

impl Pack<'_> {
    fn valid_perch(&self, pos @ [x, y, z]: Pos, lie: bool) -> bool {
        let key = ChunkPos::new(x >> 4, z >> 4);
        let Some(id) = (self.block)(x, y, z) else {
            return false;
        };
        let Some(state) = self.sim.registry.block_state(id) else {
            return false;
        };
        let target = if lie {
            state.name.ends_with("_bed")
        } else {
            match state.name.as_str() {
                "minecraft:chest" => self
                    .chunks
                    .get(&key)
                    .is_some_and(|loaded| !loaded.lids.contains_key(&pos)),
                "minecraft:furnace" => state.pairs().any(|p| p == ("lit", "true")),
                name if name.ends_with("_bed") => state.pairs().any(|p| p == ("part", "foot")),
                _ => false,
            }
        };
        target
            && self.live.owns(key)
            && self
                .live
                .chunk_state(key)
                .is_some_and(|status| status.status == FullChunkStatus::EntityTicking)
            && (self.block)(x, y + 1, z)
                .and_then(|i| self.sim.registry.block_state(i))
                .is_some_and(|s| {
                    matches!(
                        s.name.as_str(),
                        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
                    )
                })
    }

    fn perch(&self, [x, y, z]: Pos, bed: bool) -> Option<Pos> {
        let (start, end) = if bed { (-2, 6) } else { (0, 1) };
        for dy in offsets(start, end) {
            for r in 0..8 {
                for dx in offsets(0, r) {
                    for dz in offsets(if dx.abs() < r { r } else { 0 }, r) {
                        let pos = [x + dx, y + dy - 1, z + dz];
                        if self.valid_perch(pos, bed) {
                            return Some(pos);
                        }
                    }
                }
            }
        }
        None
    }

    fn sleeping_owner(&self, mob: &Mob, p: Target) -> Option<Pos> {
        if distance(mob.pose.pos, p.pos) > 100. {
            return None;
        }
        let [x, y, z] = self.sim.players.mob_view(p.id)?.1?;
        let state = self.sim.registry.block_state((self.block)(x, y, z)?)?;
        if !state.name.ends_with("_bed") {
            return None;
        }
        let foot = match state.pairs().find(|(k, _)| *k == "facing")?.1 {
            "north" => [x, y, z + 1],
            "south" => [x, y, z - 1],
            "east" => [x - 1, y, z],
            "west" => [x + 1, y, z],
            _ => return None,
        };
        if !self.valid_perch(foot, true) {
            return None;
        }
        let center = ChunkPos::new(foot[0] >> 4, foot[2] >> 4);
        for key in
            (-1..=1).flat_map(|z| (-1..=1).map(move |x| ChunkPos::new(center.x + x, center.z + z)))
        {
            let Ok(at) = self.groups.binary_search_by_key(&key, |(k, _)| *k) else {
                continue;
            };
            if self.groups[at].1.iter().any(|m| {
                m.id != mob.id
                    && m.health > 0.
                    && m.cat.rest.as_ref().is_some_and(|r| r.lying || r.relaxing)
                    && m.body(m.pose.pos)
                        .intersects_entity(&crate::registry::CollisionBox {
                            min: foot.map(|n| f64::from(n) - 2.),
                            max: foot.map(|n| f64::from(n) + 3.),
                        })
            }) {
                return None;
            }
        }
        Some(foot)
    }

    pub(super) fn rest(
        &self,
        mob: &mut Mob,
        owner: Option<Target>,
        free: bool,
        follow: bool,
    ) -> Option<(Point, Point)> {
        let mut r = mob.cat.rest.take().unwrap_or_default();
        let before = r.target;
        let near = free
            .then(|| owner.and_then(|p| self.sleeping_owner(mob, p)))
            .flatten();
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        let mut rng = mob.brain.rng();
        if let Some(pos) = near {
            r.target = Some(pos);
            r.bed = true;
            r.near_owner = true;
        } else {
            if !free
                || r.near_owner
                || follow && !r.bed
                || r.elapsed > 1200
                || r.elapsed < -r.stay
                || r.target.is_some_and(|pos| !self.valid_perch(pos, r.bed))
            {
                r.target = None;
            }
            r.on_bed = 0;
            r.near_owner = false;
            if free && select && r.target.is_none() {
                for (i, bed) in [true, false].into_iter().enumerate() {
                    if !bed && follow {
                        break;
                    }
                    if r.delay[i] > 0 {
                        r.delay[i] -= 1;
                        continue;
                    }
                    r.delay[i] = if bed {
                        40
                    } else {
                        (201 + rng.next_bounded(200)) / 2
                    };
                    if let Some(pos) = self.perch(mob.pose.pos.map(|v| v.floor() as i32), bed) {
                        r.target = Some(pos);
                        r.bed = bed;
                        let limit = 1200 + rng.next_bounded(1200);
                        r.stay = 1200 + rng.next_bounded(limit);
                        break;
                    }
                }
            }
        }
        if r.target != before {
            r.elapsed = 0;
            r.on_bed = 0;
            mob.brain.path.clear();
            mob.brain.target = None;
        }
        let target = r
            .target
            .map(|[x, y, z]| [f64::from(x) + 0.5, f64::from(y) + 1., f64::from(z) + 0.5]);
        let reached = target.is_some_and(|[x, y, z]| distance(mob.pose.pos, [x, y + 0.5, z]) < 1.);
        if r.target.is_some() {
            r.elapsed = if reached {
                r.elapsed.saturating_sub(1)
            } else {
                r.elapsed.saturating_add(1)
            };
        }
        let seat = reached && !r.bed;
        if r.seated != seat
            && mob.wolf.sit_goal != Some(true)
            && mob.wolf.seated != seat
            && self.sim.wolf_sit(self.chunks, mob)
        {
            mob.wolf.seated = seat;
        }
        r.seated = seat;
        r.relaxing = false;
        r.lying = reached && r.bed && !r.near_owner;
        if r.near_owner
            && let Some(p) = owner
            && distance(mob.pose.pos, p.pos) < 2.5
        {
            if select {
                r.on_bed = r.on_bed.saturating_add(1);
            }
            r.lying = r.on_bed > 8;
            r.relaxing = !r.lying;
            if r.relaxing {
                mob.face_player(p, false);
            }
        }
        if r.seated || r.relaxing || r.lying {
            mob.brain.path.clear();
            mob.brain.target = None;
            if !r.seated && mob.ticks % 5 == 0 {
                let name = if mob.baby() {
                    "baby_cat"
                } else if mob.cat.sound == "minecraft:royal" {
                    "cat_royal"
                } else {
                    "cat"
                };
                let volume = 0.6 + 0.4 * (rng.next_float() - rng.next_float());
                self.sim.play_sound(
                    &format!("minecraft:entity.{name}.purr"),
                    6,
                    mob.pose.pos,
                    volume,
                    1.,
                );
            }
        }
        mob.brain.random = rng.state().seed;
        mob.cat.rest = Some(r);
        target.map(|p| (p, p))
    }
}
