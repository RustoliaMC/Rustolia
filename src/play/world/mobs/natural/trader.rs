//! WanderingTraderSpawner.tick, after the local-player gate in ServerChunkCache.
use super::*;

impl Simulation {
    pub(in crate::play::world) fn trader_attempt(
        &self,
        chunks: &mut Chunks,
        random: &mut impl RandomSource,
    ) -> bool {
        if self.dimension != BuiltinDimension::Overworld {
            return false;
        }
        let rules = self.clock.rules();
        if !rules.spawn_mobs {
            return false;
        }
        let config = &self.wandering_trader;
        let data = &mut chunks.trader;
        if data.tick_delay == i32::MIN {
            data.tick_delay = config.spawn_minute_length;
            data.spawn_delay = config.spawn_day_length;
            data.spawn_chance = config.spawn_chance_min;
        }
        if !rules.spawn_wandering_traders {
            return false;
        }
        data.tick_delay = data.tick_delay.wrapping_sub(1);
        if data.tick_delay > 0 {
            return false;
        }
        data.tick_delay = config.spawn_minute_length;
        data.spawn_delay = data.spawn_delay.wrapping_sub(config.spawn_minute_length);
        if data.spawn_delay > 0 {
            return false;
        }
        data.spawn_delay = config.spawn_day_length;
        // The increment affects the next attempt, including failures in
        // the placement phase after this roll.
        let chance = data.spawn_chance;
        data.spawn_chance = chance
            .wrapping_add(config.spawn_chance_failure_increment)
            .max(config.spawn_chance_min)
            .min(config.spawn_chance_max);
        random.next_bounded(100) <= chance
    }

    pub(in crate::play::world) fn trader_success(&self, chunks: &mut Chunks) {
        chunks.trader.spawn_chance = self.wandering_trader.spawn_chance_min;
    }
}

type Point = [f64; 3];

fn waypoint(from: Point, target: Point) -> Point {
    let delta: Point = std::array::from_fn(|i| target[i] - from[i]);
    let range = delta[0].hypot(delta[1]).hypot(delta[2]);
    let fraction = (10. / range).min(1.);
    std::array::from_fn(|i| from[i] + fraction * delta[i])
}

impl Simulation {
    pub(in crate::play::world::mobs) fn trader_wander(
        &self,
        mob: &mut Mob,
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
        block: &dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> io::Result<Option<(Point, Point)>> {
        let previous_target = mob.trader.target;
        let goal = self.trader_goal(mob, groups)?;
        if previous_target.is_some() && mob.trader.target.is_none() {
            mob.brain.path.clear();
            mob.brain.target = None;
        }
        let Some((step, look)) = goal else {
            return Ok(None);
        };
        // Drinking, trade customers, hostile avoidance and the home
        // restriction are handled by the trader's higher-priority goals.
        let Some([x, y, z]) = mob.trader.target.filter(|p| p.map(f64::from) == look) else {
            return Ok(Some((step, look)));
        };
        let target = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        let from = mob.pose.pos;
        let distance = |p: Point| {
            (p[0] - target[0])
                .hypot(p[1] - target[1])
                .hypot(p[2] - target[2])
        };
        if !mob.brain.path.is_empty()
            && let Some(prior) = mob.brain.target
            && distance(prior) < distance(from)
            && (prior[0] - from[0]).hypot(prior[2] - from[2]) > 1.
        {
            return Ok(Some((prior, target)));
        }
        let [x, y, z] = waypoint(from, target).map(|v| v.floor() as i32);
        for dy in [0, -1, 1, -2, 2, -3, 3] {
            if mob.reaches_poi(&self.registry, block, [x, y + dy, z], 0) {
                let next = [f64::from(x) + 0.5, f64::from(y + dy), f64::from(z) + 0.5];
                return Ok(Some((next, target)));
            }
        }
        // The pathfinder can still make partial progress toward a target
        // whose column is currently outside the region's terrain view.
        Ok(Some((waypoint(from, target), target)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wander_goes_directly_to_near_targets_and_advances_toward_distant_targets() {
        let from = [0.5, 64., 0.5];
        assert_eq!(waypoint(from, [3.5, 64., 4.5]), [3.5, 64., 4.5]);
        let target = [30.5, 64., 40.5];
        let step = waypoint(from, target);
        assert_eq!(step, [6.5, 64., 8.5]);
        assert_eq!(waypoint(step, target), [12.5, 64., 16.5]);
    }
}
