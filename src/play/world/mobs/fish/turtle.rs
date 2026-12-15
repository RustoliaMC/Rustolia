//! Turtle home, beach nesting and travel. Only the home and egg flag
//! survive a save. A previously chosen nest is rechecked before every dig.
use super::*;
use crate::play::{HitMob, TurtleAction, TurtleEvent};

fn hit(mob: &Mob) -> HitMob {
    HitMob {
        uuid: mob.uuid,
        kind: mob.kind.id(),
        pose: mob.pose,
        health: mob.health,
    }
}

impl Simulation {
    pub(in crate::play::world) fn turtle_hatchling(
        &self,
        chunk: &Arc<ChunkData>,
        [x, y, z]: Cell,
        index: u8,
    ) -> io::Result<Option<Mob>> {
        let pos = [
            f64::from(x) + 0.3 + 0.2 * f64::from(index),
            f64::from(y),
            f64::from(z) + 0.3,
        ];
        let mut baby = self.spawn(Kind::Turtle, pos, false)?;
        baby.age = -24_000;
        baby.turtle.as_mut().unwrap().home = [x, y, z];
        baby.spawn_origin = Some(crate::mobs::SpawnOrigin::Egg);
        Ok(self
            .approve_creature(&baby, events::CreatureSpawnReason::Egg, || chunk.clone())
            .then_some(baby))
    }

    fn turtle_event(
        &self,
        chunks: &Chunks,
        mob: &Mob,
        pos: Cell,
        action: TurtleAction,
    ) -> Option<i32> {
        let Some(callback) = &self.turtle_events else {
            return Some(match action {
                TurtleAction::Lay(amount) => amount,
                _ => 0,
            });
        };
        let turtle = mob.turtle.as_ref()?;
        let key = ChunkPos::new(pos[0] >> 4, pos[2] >> 4);
        let owner = self
            .owner
            .upgrade()
            .filter(|o| o.owns(key) && o.owns(mob.pose.chunk()))?;
        let chunk = chunks.get(&key)?.chunk.read().unwrap().clone();
        callback(TurtleEvent {
            entity: mob.id,
            mob: hit(mob),
            home: turtle.home,
            has_egg: turtle.has_egg,
            pos,
            action,
            chunk,
            owner,
        })
    }
}

impl Schools<'_> {
    fn nesting_site(&self, [x, y, z]: Cell) -> bool {
        self.active(ChunkPos::new(x >> 4, z >> 4))
            && (self.block)(x, y - 1, z)
                .and_then(|id| self.sim.registry.block_state(id))
                .is_some_and(|s| {
                    matches!(
                        s.name.as_str(),
                        "minecraft:sand" | "minecraft:red_sand" | "minecraft:suspicious_sand"
                    )
                })
            && (self.block)(x, y, z)
                .and_then(|id| self.sim.registry.block_metadata(id))
                .is_some_and(|b| b.is_air)
    }

    fn turtle_destination(&self, [x, y, z]: Cell, nesting: bool) -> Option<Cell> {
        let max = if nesting { 16 } else { 24 };
        for radius in 0i32..max {
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if dx.abs().max(dz.abs()) != radius
                        || !self.active(ChunkPos::new((x + dx) >> 4, (z + dz) >> 4))
                    {
                        continue;
                    }
                    for dy in [0, -1, 1] {
                        let next = [x + dx, y + dy, z + dz];
                        if if nesting {
                            self.nesting_site(next)
                        } else {
                            self.water(next)
                        } {
                            return Some(next);
                        }
                    }
                }
            }
        }
        None
    }

    fn turtle_goal(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        family: Option<(Point, Point)>,
    ) -> (Option<Point>, f32) {
        let baby = mob.baby();
        let pos = mob.pose.pos;
        let at = cell(pos);
        let water = mob.fish.in_water;
        let state = mob.turtle.as_ref().unwrap();
        let home = center(state.home);
        let to_home = distance(home, pos);
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id).rem_euclid(40) == 0;
        if mob.brain.panic > 0 || mob.hurt_ticks == 9 {
            let water_goal = self.turtle_destination(at, false).map(center);
            return (water_goal, 1.2);
        }
        if mob.brain.mate.is_some() {
            return (family.map(|f| f.0), 1.);
        }
        if state.has_egg && to_home < 81. {
            let mut site = state.nest.filter(|p| self.nesting_site(*p));
            if site.is_none() && (select || self.nesting_site(at)) {
                site = self.turtle_destination(at, true);
            }
            let previous = state.nest;
            let turtle = mob.turtle.as_mut().unwrap();
            turtle.going_home = false;
            turtle.nest = site;
            if previous != site {
                turtle.digging = 0;
            }
            if let Some([x, y, z]) = site {
                let destination = center([x, y, z]);
                if !water && distance(destination, pos) < 1. {
                    if turtle.digging == 0 {
                        if self
                            .sim
                            .turtle_event(chunks, mob, [x, y - 1, z], TurtleAction::Dig)
                            .is_some()
                        {
                            mob.turtle.as_mut().unwrap().digging = 1;
                        }
                    } else if turtle.digging > 200 {
                        self.turtle_nests.push((mob.id, [x, y, z]));
                        return (None, 0.);
                    }
                    let turtle = mob.turtle.as_mut().unwrap();
                    if turtle.digging > 0 {
                        turtle.digging += 1;
                        if turtle.digging % 5 == 0
                            && let Some(block) = (self.block)(x, y - 1, z)
                            && let Some(loaded) = chunks.get(&ChunkPos::new(x >> 4, z >> 4))
                        {
                            loaded.effects.level_event_data([x, y, z], 2001, block);
                        }
                    }
                    return (None, 0.);
                }
                return (Some(destination), 1.);
            }
        }
        if let Some((goal, _)) = family {
            return (Some(goal), 1.1);
        }
        let mut rng = mob.brain.rng();
        let turtle = mob.turtle.as_mut().unwrap();
        if turtle.going_home {
            if to_home < 256. {
                turtle.home_ticks += 1;
            }
            if to_home < 49. || turtle.home_ticks > 600 {
                turtle.going_home = false;
            }
        }
        let start = !turtle.going_home
            && !baby
            && to_home >= 49.
            && (turtle.has_egg || to_home > 4096. && rng.next_bounded(350) == 0);
        if start
            && self
                .sim
                .turtle_event(chunks, mob, at, TurtleAction::Home)
                .is_some()
        {
            let turtle = mob.turtle.as_mut().unwrap();
            turtle.going_home = true;
            turtle.home_ticks = 0;
            turtle.travel = None;
        }
        let turtle = mob.turtle.as_mut().unwrap();
        if turtle.going_home {
            mob.brain.random = rng.state().seed;
            return (Some(home), 1.);
        }
        if !water {
            if select || turtle.travel.is_some_and(|dest| !self.water(cell(dest))) {
                turtle.travel = self.turtle_destination(at, false).map(center);
            }
            mob.brain.random = rng.state().seed;
            return (turtle.travel, if baby { 2. } else { 1. });
        }
        if !turtle.has_egg
            && mob.in_love <= 0
            && (turtle.travel.is_none_or(|dest| distance(dest, pos) < 4.)
                || select && mob.brain.path.is_empty())
        {
            let dx = rng.next_int_inclusive(-512, 512);
            let mut dy = rng.next_int_inclusive(-4, 4);
            let dz = rng.next_int_inclusive(-512, 512);
            if pos[1] + f64::from(dy) > f64::from(self.sim.sea_level - 1) {
                dy = 0;
            }
            turtle.travel = Some(center([at[0] + dx, at[1] + dy, at[2] + dz]));
        }
        mob.brain.random = rng.state().seed;
        (turtle.travel, 1.)
    }

    pub(in crate::play::world::mobs) fn turtle(
        &mut self,
        mob: &mut Mob,
        chunks: &Chunks,
        family: Option<(Point, Point)>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let water = mob.immersion(&self.sim.registry, self.block)[0] > 0.;
        mob.fish.in_water = water;
        let (goal, pace) = self.turtle_goal(mob, chunks, family);
        if pace == 0. {
            mob.brain.path.clear();
            return ([0.; 2], false, None);
        }
        if !water {
            return mob.steer(
                &self.sim.registry,
                self.block,
                &[],
                goal.map(|dest| (dest, dest)),
            );
        }
        let pos = mob.pose.pos;
        let select = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        let waypoint = self.waypoint(mob, goal, select);
        mob.pose.motion[1] += 0.005;
        let Some(to) = waypoint else {
            mob.fish.speed = 0.;
            return ([0.; 2], false, None);
        };
        let [x, y, z] = std::array::from_fn(|i| to[i] - pos[i]);
        let len = distance(pos, to).sqrt();
        if len < 1e-5 {
            return ([0.; 2], false, None);
        }
        let yaw = crate::mobs::aim_degrees(z, x) - 90.;
        mob.pose.rotation[0] +=
            ((yaw - mob.pose.rotation[0] + 180.).rem_euclid(360.) - 180.).clamp(-90., 90.);
        mob.brain.body_yaw = mob.pose.rotation[0];
        mob.brain.head_yaw = mob.pose.rotation[0];
        let mut speed = mob.fish.speed;
        let turtle = mob.turtle.as_ref().unwrap();
        if distance(center(turtle.home), pos) >= 256. {
            speed = (speed * 0.5).max(0.08);
        }
        if mob.baby() {
            speed = (speed / 3.).max(0.06);
        }
        mob.fish.speed = speed + 0.125 * (pace * mob.movement_speed() - speed);
        mob.pose.motion[1] += f64::from(mob.fish.speed) * y / len * 0.1;
        ([0., mob.fish.speed], !self.water(cell(to)) && y > 0.3, None)
    }

    pub(in crate::play::world::mobs) fn lay_eggs(
        &self,
        next: &mut HashMap<ChunkPos, Vec<Mob>>,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        for &(id, pos) in &self.turtle_nests {
            let Some(mob) = next
                .values_mut()
                .flatten()
                .find(|m| m.id == id && m.health > 0.)
            else {
                continue;
            };
            let mut rng = mob.brain.rng();
            let eggs = rng.next_int_inclusive(1, 4);
            mob.brain.random = rng.state().seed;
            if let Some(count) = self
                .sim
                .turtle_event(chunks, mob, pos, TurtleAction::Lay(eggs))
            {
                farming::turtle::lay(
                    self.sim,
                    chunks,
                    ground,
                    flow,
                    (mob.id, hit(mob)),
                    pos,
                    count,
                )?;
            }
            // Paper clears the egg even if one of the two lay events was vetoed.
            let turtle = mob.turtle.as_mut().unwrap();
            turtle.has_egg = false;
            turtle.digging = 0;
            turtle.nest = None;
            turtle.travel = None;
            mob.in_love = 600;
        }
        Ok(())
    }
}
