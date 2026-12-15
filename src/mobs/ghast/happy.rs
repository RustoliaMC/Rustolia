//! HappyGhast shares the adult float controller with hostile ghasts. Its
//! passenger list and the stop-on-landing timeout belong to the owner.
use super::*;

fn near_block(registry: &RegistrySnapshot, read: &Read<'_>, pos: [i32; 3]) -> bool {
    let air = |[x, y, z]: [i32; 3]| {
        read(x, y, z)
            .and_then(|id| registry.block_metadata(id))
            .map(|m| m.is_air)
    };
    if air(pos) != Some(true) {
        return false;
    }
    for axis in [1, 2, 0] {
        for step in [-1, 1] {
            let mut p = pos;
            for _ in 1..16 {
                p[axis] += step;
                match air(p) {
                    Some(false) => return true,
                    None => break,
                    Some(true) => {}
                }
            }
        }
    }
    false
}

pub(super) fn destination(
    from: Point,
    home: Option<([i32; 3], i32)>,
    careful: bool,
    registry: &RegistrySnapshot,
    read: &Read<'_>,
    random: &mut impl RandomSource,
    above_surface: impl Fn(Point) -> bool,
) -> Point {
    let mut choose = || from.map(|v| v + f64::from((random.next_float() * 2. - 1.) * 16.));
    // Ordinary ghasts use distanceToBlocks == 0, so even over open sky
    // their first unrestricted position is accepted.
    if !careful {
        return choose();
    }
    let mut candidate = None;
    for _ in 0..64 {
        let to = choose();
        candidate = None;
        if let Some((origin, radius)) = home
            && length_squared(difference(to, origin.map(|v| f64::from(v) + 0.5)))
                >= f64::from(radius * radius)
        {
            continue;
        }
        if near_block(registry, read, to.map(|v| v.floor() as i32)) {
            return to;
        }
        candidate = Some(to);
    }
    let mut to = candidate.unwrap_or_else(choose);
    if above_surface(to) {
        to[1] = from[1] - (from[1] - to[1]).abs();
    }
    to
}

impl Mob {
    pub(super) fn careful_ghast_path(
        &self,
        registry: &RegistrySnapshot,
        read: &Read<'_>,
        body: CollisionBox,
        goal: CollisionBox,
        to: Point,
    ) -> bool {
        let margin = CollisionBox {
            min: goal.min.map(|v| v - 1.),
            max: goal.max.map(|v| v + 1.),
        };
        let from = self.pose.pos;
        let swept = body.swept(difference(to, from));
        let lo: [i32; 3] = std::array::from_fn(|i| swept.min[i].min(margin.min[i]).floor() as i32);
        let hi: [i32; 3] = std::array::from_fn(|i| swept.max[i].max(margin.max[i]).floor() as i32);
        let [water, lava] = self.immersion(registry, read);
        for x in lo[0]..=hi[0] {
            for z in lo[2]..=hi[2] {
                for y in lo[1]..=hi[1] {
                    let min = [x, y, z].map(f64::from);
                    let cell = CollisionBox {
                        min,
                        max: min.map(|v| v + 1.),
                    };
                    let at_goal = cell.intersects(&margin);
                    if !at_goal {
                        if body.intersects(&cell) {
                            continue;
                        }
                        let obstacle = CollisionBox {
                            min: std::array::from_fn(|i| cell.min[i] - (body.max[i] - from[i])),
                            max: std::array::from_fn(|i| cell.max[i] + (from[i] - body.min[i])),
                        };
                        if crate::targeting::clip_entity(from, to, obstacle).is_none() {
                            continue;
                        }
                    }
                    let Some(id) = read(x, y, z) else {
                        return false;
                    };
                    let Some(meta) = registry.block_metadata(id) else {
                        return false;
                    };
                    if meta.is_air {
                        continue;
                    }
                    if at_goal && !meta.collision.is_empty() {
                        return false;
                    }
                    if registry.block_state(id).is_some_and(|s| {
                        matches!(
                            s.name.as_str(),
                            "minecraft:sweet_berry_bush"
                                | "minecraft:cactus"
                                | "minecraft:wither_rose"
                                | "minecraft:magma_block"
                                | "minecraft:fire"
                                | "minecraft:pointed_dripstone"
                        )
                    }) {
                        return false;
                    }
                    if let Some(fluid) = registry.fluid_state(meta.fluid_state) {
                        match fluid.name.as_str() {
                            "minecraft:water" | "minecraft:flowing_water"
                                if at_goal || water == 0. =>
                            {
                                return false;
                            }
                            "minecraft:lava" | "minecraft:flowing_lava"
                                if at_goal || lava == 0. =>
                            {
                                return false;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        true
    }

    /// Weak seats disappear on dismount, disconnect and world changes. Detect
    /// departures before compacting, without retaining a player across ticks.
    pub(crate) fn tick_ghast_seats(&mut self, players: &[Target]) -> bool {
        self.compact_ghast_seats();
        let aboard = self.ghast_seats().count() as u8;
        let departed = aboard < self.brain.ghast.aboard;
        let body = self.body(self.pose.pos);
        let above = players.iter().any(|p| {
            let [x, y, z] = p.pos;
            y >= body.max[1] - 1e-5
                && y < body.max[1] + (body.max[1] - body.min[1]) * 0.5
                && x >= body.min[0] - 1.
                && x < body.max[0] + 1.
                && z >= body.min[2] - 1.
                && z < body.max[2] + 1.
                && !self.ghast_seats().any(|s| s.player == p.id)
        });
        let baby = self.baby();
        let flight = &mut self.brain.ghast;
        flight.aboard = aboard;
        flight.holder_ticks = flight.holder_ticks.saturating_sub(1);
        if departed || above {
            flight.still = 10;
        } else if self.ticks > 60 && flight.still > 0 {
            flight.still -= 1;
        }
        if aboard == 0 && self.leash.is_none() {
            let radius = if !baby && self.horse.armor.is_none() {
                64
            } else {
                32
            };
            let pos = self.pose.pos.map(|v| v.floor() as i32);
            if departed
                || flight.home.is_none_or(|(origin, old)| {
                    old != radius
                        || length_squared(difference(pos.map(f64::from), origin.map(f64::from)))
                            >= f64::from((radius + 16) * (radius + 16))
                })
            {
                flight.home = Some((pos, radius));
            }
        }
        departed && aboard == 0
    }

    pub(crate) fn happy_flight(
        &mut self,
        registry: &RegistrySnapshot,
        read: &Read<'_>,
        players: &[Target],
        goal: Option<Point>,
        above_surface: impl Fn(Point) -> bool,
    ) -> io::Result<[f32; 2]> {
        self.brain.controlled = false;
        self.brain.flight[1] = 0.;
        if self.brain.ghast.still > 0 {
            self.pose.motion = [0.; 3];
            self.brain.ghast.wanted = None;
            return Ok([0.; 2]);
        }
        if self.horse.armor.is_some() && self.steer_rider() {
            return Ok(self.ridden_input());
        }
        let from = self.pose.pos;
        let baby = self.baby();
        let attraction = self
            .brain
            .tempted
            .and_then(|id| players.iter().find(|target| target.id == id))
            .map(|target| target.pos)
            .or_else(|| {
                if !baby || self.brain.panic > 0 {
                    return None;
                }
                players
                    .iter()
                    .map(|target| (length_squared(difference(target.pos, from)), target.pos))
                    .filter(|(d, _)| (9.0..=256.).contains(d))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|p| p.1)
                    .or(goal)
            });
        let [x, _, z] = attraction.map_or(self.pose.motion, |pos| difference(pos, from));
        let yaw = -aim_degrees(x, z);
        self.pose.rotation[0] = yaw;
        self.brain.head_yaw = yaw;
        self.brain.body_yaw = yaw;
        if let Some(pos) = attraction {
            if length_squared(difference(pos, from)) < if baby { 9. } else { 49. } {
                self.brain.ghast.wanted = None;
                return Ok([0.; 2]);
            }
            self.brain.ghast.wanted = Some(pos);
        }
        self.ghast_float(registry, read, above_surface)?;
        Ok([0.; 2])
    }
}
