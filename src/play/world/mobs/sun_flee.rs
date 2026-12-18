//! Keep unhelmeted undead out of daytime sun.
use super::*;
use crate::play::world::point_light::direct_sky;

type Pos = [i32; 3];
type Steering = ([f32; 2], bool, Option<crate::mobs::Strike>);

pub(super) struct Sun<'a> {
    sim: &'a Simulation,
    terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>,
    day: i32,
    clear: bool,
}

fn active(kind: Kind, day: i32, clear: bool, helmeted: bool) -> bool {
    clear
        && !helmeted
        && !(12542..23460).contains(&day.rem_euclid(24000))
        && matches!(
            kind,
            Kind::Skeleton
                | Kind::Stray
                | Kind::Bogged
                | Kind::Parched
                | Kind::Zombie
                | Kind::Drowned
                | Kind::ZombieVillager
        )
}

fn within_range([x, y, z]: Pos, [a, b, c]: Pos) -> bool {
    let dx = f64::from(x) - f64::from(a);
    let dz = f64::from(z) - f64::from(c);
    dx * dx + dz * dz <= 100. && y.abs_diff(b) <= 3
}

fn shelter([x, y, z]: Pos, mut reachable_cover: impl FnMut(Pos) -> bool) -> Option<Pos> {
    let mut candidates = Vec::new();
    for dx in -10i32..=10 {
        for dz in -10i32..=10 {
            let horizontal = dx * dx + dz * dz;
            if horizontal > 100 {
                continue;
            }
            for dy in -3..=3 {
                let p = [x + dx, y + dy, z + dz];
                if p != [x, y, z] {
                    candidates.push((horizontal + dy * dy, p));
                }
            }
        }
    }
    candidates.sort_unstable();
    candidates
        .into_iter()
        .map(|(_, p)| p)
        .find(|&p| reachable_cover(p))
}

impl<'a> Sun<'a> {
    pub(super) fn new(sim: &'a Simulation, terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>) -> Self {
        let (day, weather) = sim.clock.climate();
        let clear = sim.dimension == crate::level::BuiltinDimension::Overworld
            && !weather.is_raining()
            && !weather.is_thundering();
        Self {
            sim,
            terrain,
            day,
            clear,
        }
    }

    fn active(&self, mob: &Mob) -> bool {
        // Check the actual equipment slot, including a plugin helmet.
        let helmet = mob
            .plugin_equipment_slot(5)
            .map_or_else(|| mob.gear.helmet(), Option::is_some);
        active(mob.kind, self.day, self.clear, helmet)
    }

    fn sky(&self, [x, y, z]: Pos) -> Option<bool> {
        let chunk = self.terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
        Some(chunk.sky_light(x, y, z).map_or_else(
            || y >= direct_sky(chunk, &self.sim.registry, x, y, z).sky,
            |sky| sky == 15,
        ))
    }

    fn water(&self, block: &dyn Fn(i32, i32, i32) -> Option<u32>, [x, y, z]: Pos) -> bool {
        block(x, y, z)
            .and_then(|id| self.sim.registry.block_metadata(id))
            .filter(|meta| meta.has_fluid)
            .and_then(|meta| self.sim.registry.fluid_state(meta.fluid_state))
            .is_some_and(|fluid| {
                matches!(
                    fluid.name.as_str(),
                    "minecraft:water" | "minecraft:flowing_water"
                )
            })
    }

    fn exposed(&self, block: &dyn Fn(i32, i32, i32) -> Option<u32>, feet: Pos, eye: Pos) -> bool {
        !self.water(block, feet) && self.sky(eye) == Some(true)
    }

    // Ground navigation rejects fluids. Treat the destination water column
    // as a landing surface for pathfinding. Travel still sees real water.
    fn navigation<'b>(
        &'b self,
        block: &'b dyn Fn(i32, i32, i32) -> Option<u32>,
        kind: Kind,
        target @ [tx, ty, tz]: Pos,
    ) -> impl Fn(i32, i32, i32) -> Option<u32> + 'b {
        let water_landing = kind != Kind::Drowned && self.water(block, target);
        let registry = &self.sim.registry;
        move |x, y, z| {
            let id = block(x, y, z)?;
            if water_landing
                && x == tx
                && z == tz
                && registry
                    .block_state(id)
                    .is_some_and(|s| s.name == "minecraft:water")
            {
                return match y - ty {
                    -1 => registry.default_block_state("minecraft:stone"),
                    0 | 1 => registry.default_block_state("minecraft:air"),
                    _ => Some(id),
                };
            }
            Some(id)
        }
    }

    pub(super) fn steer(
        &self,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Option<Steering> {
        let cover @ [x, y, z] = self.flee(mob, block)?;
        let navigation = self.navigation(block, mob.kind, cover);
        let point = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        Some(mob.steer(&self.sim.registry, &navigation, &[], Some((point, point))))
    }

    fn flee(&self, mob: &Mob, block: &dyn Fn(i32, i32, i32) -> Option<u32>) -> Option<Pos> {
        if !self.active(mob) || mob.brain.panic > 0 || mob.leash.is_some() {
            return None;
        }
        let feet = mob.pose.pos.map(|v| v.floor() as i32);
        let eye = mob.eyes().map(|v| v.floor() as i32);
        if !self.exposed(block, feet, eye) {
            return None;
        }
        let eye_height = (mob.eyes()[1] - mob.pose.pos[1]).floor() as i32;
        let cover = |p @ [x, y, z]: Pos| {
            self.water(block, p) || self.sky([x, y + eye_height, z]) == Some(false)
        };
        if let Some(&p) = mob.brain.path.first()
            && within_range(feet, p)
            && cover(p)
        {
            return Some(p);
        }
        if mob.ticks > 1 && mob.ticks.wrapping_add(mob.id).rem_euclid(10) != 0 {
            return None;
        }
        let meta = |[x, y, z]: Pos| self.sim.registry.block_metadata(block(x, y, z)?);
        shelter(feet, |p @ [x, y, z]| {
            meta(p).is_some_and(|m| m.collision.is_empty())
                && meta([x, y + 1, z]).is_some_and(|m| m.collision.is_empty())
                && (meta([x, y - 1, z]).is_some_and(|m| m.sturdy_faces & 2 != 0)
                    || self.water(block, p))
                && cover(p)
                && mob.reaches_poi(
                    &self.sim.registry,
                    &self.navigation(block, mob.kind, p),
                    p,
                    0,
                )
        })
    }

    pub(super) fn restrict(
        &self,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> bool {
        if !self.active(mob) || mob.brain.pursuing || mob.brain.panic > 0 || mob.leash.is_some() {
            return false;
        }
        let feet = mob.pose.pos.map(|v| v.floor() as i32);
        let eye = mob.eyes().map(|v| v.floor() as i32);
        if self.exposed(block, feet, eye) {
            return false;
        }
        let height = (mob.eyes()[1] - mob.pose.pos[1]).floor() as i32;
        let enters_sun = |p @ [x, y, z]: [i32; 3]| self.exposed(block, p, [x, y + height, z]);
        if mob.brain.path.first().copied().is_some_and(enters_sun)
            || mob.brain.path.last().copied().is_some_and(enters_sun)
        {
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.pose.motion[0] = 0.;
            mob.pose.motion[2] = 0.;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daytime_goal_requires_clear_weather_and_no_helmet() {
        for kind in [
            Kind::Skeleton,
            Kind::Stray,
            Kind::Bogged,
            Kind::Parched,
            Kind::Zombie,
            Kind::Drowned,
            Kind::ZombieVillager,
        ] {
            assert!(active(kind, 6000, true, false));
            assert!(!active(kind, 18000, true, false));
            assert!(!active(kind, 6000, false, false));
            assert!(!active(kind, 6000, true, true));
        }
        assert!(!active(Kind::Husk, 6000, true, false));
    }

    #[test]
    fn finds_nearest_reachable_cover_within_range() {
        let from = [0, 64, 0];
        assert_eq!(
            shelter(from, |p| matches!(p, [2, 64, 0] | [0, 67, -10])),
            Some([2, 64, 0])
        );
        assert_eq!(shelter(from, |p| p == [0, 67, -10]), Some([0, 67, -10]));
        assert_eq!(
            shelter(from, |p| matches!(p, [0, 68, 0] | [8, 64, 8] | [11, 64, 0])),
            None
        );
    }
}
