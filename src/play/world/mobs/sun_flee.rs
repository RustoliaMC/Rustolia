//! Skeleton daylight goals and ground path truncation.
use super::*;
use crate::play::world::point_light::direct_sky;
use crate::random::RandomSource;

type Pos = [i32; 3];
type Steering = ([f32; 2], bool, Option<crate::mobs::Strike>);

pub(super) struct Sun<'a> {
    sim: &'a Simulation,
    terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>,
    darkness: u8,
    bright: bool,
}

fn can_flee(kind: Kind, bright: bool, helmeted: bool, burning: bool, has_target: bool) -> bool {
    bright
        && !helmeted
        && burning
        && !has_target
        && matches!(kind, Kind::Skeleton | Kind::Stray | Kind::Bogged)
}

fn shelter(
    [x, y, z]: Pos,
    random: &mut impl RandomSource,
    mut shaded: impl FnMut(Pos) -> bool,
) -> Option<Pos> {
    (0..10).find_map(|_| {
        let pos = [
            x + random.next_bounded(20) - 10,
            y + random.next_bounded(6) - 3,
            z + random.next_bounded(20) - 10,
        ];
        shaded(pos).then_some(pos)
    })
}

// The path is stored with its next node at the end.
fn trim_exposed_path(path: &mut Vec<Pos>, exposed: impl FnMut(&Pos) -> bool) -> bool {
    if let Some(index) = path.iter().rposition(exposed) {
        path.drain(..=index);
        return true;
    }
    false
}

fn helmeted(mob: &Mob) -> bool {
    mob.plugin_equipment_slot(5)
        .map_or_else(|| mob.gear.helmet(), Option::is_some)
}

impl<'a> Sun<'a> {
    pub(super) fn new(sim: &'a Simulation, terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>) -> Self {
        let (day, weather) = sim.clock.climate();
        let darkness = crate::mobs::sky_darkening(day, weather.rain, weather.thunder);
        Self {
            sim,
            terrain,
            darkness,
            bright: sim.dimension == crate::level::BuiltinDimension::Overworld && darkness < 4,
        }
    }

    fn sky(&self, [x, y, z]: Pos) -> Option<bool> {
        let chunk = self.terrain.get(&ChunkPos::new(x >> 4, z >> 4))?;
        Some(chunk.sky_light(x, y, z).map_or_else(
            || y >= direct_sky(chunk, &self.sim.registry, x, y, z).sky,
            |sky| sky == 15,
        ))
    }

    fn shaded(&self, pos: Pos) -> bool {
        if self.sky(pos) != Some(false) {
            return false;
        }
        // The float brightness curve at raw level 12 is just above one half.
        // Monster.getWalkTargetValue is negative above that brightness.
        const MIN_LIGHT: u8 = 12;
        let Ok((sky, block)) = super::super::point_light::Light::default().threshold::<MIN_LIGHT>(
            self.terrain,
            &self.sim.registry,
            pos,
            true,
        ) else {
            return false;
        };
        block.max(sky.saturating_sub(self.darkness)) >= MIN_LIGHT
    }

    pub(super) fn steer(
        &self,
        mob: &mut Mob,
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Option<Steering> {
        let running = mob
            .brain
            .sun_shelter
            .take()
            .filter(|_| !mob.brain.path.is_empty());
        if mob.no_ai || mob.leash.is_some() || mob.brain.avoiding {
            return None;
        }
        let [x, y, z] = if let Some(pos) = running {
            pos
        } else {
            let feet = mob.pose.pos.map(|v| v.floor() as i32);
            if !can_flee(
                mob.kind,
                self.bright,
                helmeted(mob),
                mob.fire_ticks > 0,
                mob.brain.prey.is_some(),
            ) || self.sky(feet) != Some(true)
                || (mob.ticks > 1 && mob.ticks.wrapping_add(mob.id) & 1 != 0)
            {
                return None;
            }
            let mut random = mob.brain.rng();
            let cover = shelter(feet, &mut random, |pos| self.shaded(pos));
            mob.brain.random = random.state().seed;
            let cover = cover?;
            mob.brain.path.clear();
            mob.brain.target = None;
            cover
        };
        let point = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        let steering = mob.steer(&self.sim.registry, block, &[], Some((point, point)));
        if !mob.brain.path.is_empty() {
            mob.brain.sun_shelter = Some([x, y, z]);
        }
        Some(steering)
    }

    pub(super) fn restrict(&self, mob: &mut Mob) -> bool {
        if mob.brain.path.is_empty() || !self.bright || !mob.kind.skeleton_family() || helmeted(mob)
        {
            return false;
        }
        let [x, y, z] = mob.pose.pos;
        let start = [x.floor() as i32, (y + 0.5).floor() as i32, z.floor() as i32];
        if self.sky(start) != Some(false)
            || !trim_exposed_path(&mut mob.brain.path, |&node| self.sky(node) == Some(true))
        {
            return false;
        }
        if mob.brain.path.is_empty() {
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
    use crate::random::LegacyRandomSource;

    #[test]
    fn sun_flee_starts_only_for_burning_skeletons_without_a_target() {
        for kind in [Kind::Skeleton, Kind::Stray, Kind::Bogged] {
            assert!(can_flee(kind, true, false, true, false));
            assert!(!can_flee(kind, false, false, true, false));
            assert!(!can_flee(kind, true, true, true, false));
            assert!(!can_flee(kind, true, false, false, false));
            assert!(!can_flee(kind, true, false, true, true));
        }
        for kind in [
            Kind::Zombie,
            Kind::ZombieVillager,
            Kind::Drowned,
            Kind::Parched,
        ] {
            assert!(!can_flee(kind, true, false, true, false));
        }
    }

    #[test]
    fn sun_flee_samples_ten_positions_and_trims_at_first_exposed_node() {
        let mut random = LegacyRandomSource::new(81);
        let mut visited = Vec::new();
        assert_eq!(
            shelter([0, 64, 0], &mut random, |pos| {
                visited.push(pos);
                false
            }),
            None
        );
        assert_eq!(visited.len(), 10);
        assert!(visited.iter().all(|p| (-10..10).contains(&p[0])
            && (61..67).contains(&p[1])
            && (-10..10).contains(&p[2])));
        let mut random = LegacyRandomSource::new(81);
        assert_eq!(
            shelter([0, 64, 0], &mut random, |pos| pos == visited[2]),
            Some(visited[2])
        );

        let mut path = vec![[4, 64, 0], [3, 64, 0], [2, 64, 0], [1, 64, 0]];
        assert!(trim_exposed_path(&mut path, |p| p[0] == 2 || p[0] == 3));
        assert_eq!(path, [[1, 64, 0]]);
    }
}
