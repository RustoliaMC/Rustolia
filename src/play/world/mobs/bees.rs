//! Active bee goals. All queries use the region snapshot. No ticket is
//! acquired to inspect a prospective flower, nest, or flight waypoint.
use super::*;
use crate::mobs::Strike;
use crate::nbt::Tag;
use crate::random::{LegacyRandomSource, RandomSource};
use std::cell::OnceCell;
mod combat;
mod parrot;
mod path;

type Point = [f64; 3];
type Cell = [i32; 3];
type Move = Option<(Point, f32)>;

fn cell(p: Point) -> Cell {
    p.map(|v| v.floor() as i32)
}
fn center(p: Cell) -> Point {
    p.map(|v| f64::from(v) + 0.5)
}
fn distance(a: Point, b: Point) -> f64 {
    let [x, y, z] = std::array::from_fn(|i| a[i] - b[i]);
    x * x + y * y + z * z
}

pub(super) struct Flight<'a> {
    sim: &'a Simulation,
    chunks: &'a Chunks,
    terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>,
    block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
    rain: OnceCell<bool>,
    stay: OnceCell<bool>,
    online: OnceCell<HashMap<[u8; 16], i32>>,
}

impl<'a> Flight<'a> {
    pub(super) fn new(
        sim: &'a Simulation,
        chunks: &'a Chunks,
        terrain: &'a HashMap<ChunkPos, Arc<ChunkData>>,
        block: &'a dyn Fn(i32, i32, i32) -> Option<u32>,
    ) -> Self {
        Self {
            sim,
            chunks,
            terrain,
            block,
            rain: OnceCell::new(),
            stay: OnceCell::new(),
            online: OnceCell::new(),
        }
    }

    fn flower(&self, [x, y, z]: Cell) -> bool {
        let Some(state) = (self.block)(x, y, z).and_then(|id| self.sim.registry.block_state(id))
        else {
            return false;
        };
        crate::mobs::bee_flower(&state.name)
            && !state.pairs().any(|p| p == ("waterlogged", "true"))
            && (state.name != "minecraft:sunflower"
                || state.pairs().any(|p| p == ("half", "upper")))
    }

    fn nearby_flower(&self, mob: &Mob) -> Option<Cell> {
        // BlockPos.withinManhattan visits the entire 11-cube in rings;
        // within a ring, ascending X then Y and positive Z before negative.
        let [x, y, z] = cell(mob.pose.pos);
        let mut candidates = 0;
        for d in 0i32..=15 {
            let r = d.min(5);
            for dx in -r..=r {
                let ry = (d - dx.abs()).min(5);
                for dy in -ry..=ry {
                    let dz = d - dx.abs() - dy.abs();
                    if dz > 5 {
                        continue;
                    }
                    for offset in [dz, -dz] {
                        let pos = [x + dx, y + dy, z + offset];
                        if self.flower(pos) {
                            if d == 0 || self.route(cell(mob.pose.pos), pos).is_some() {
                                return Some(pos);
                            }
                            candidates += 1;
                            if candidates == 8 {
                                return None;
                            }
                        }
                        if dz == 0 {
                            break;
                        }
                    }
                }
            }
        }
        None
    }

    // The only supported bee homes are loaded, validated block entities.
    // Use the saved positions instead of a 41^3 block scan per lookup.
    fn home(&self, mob: &mut Mob) -> Option<Cell> {
        let origin = cell(mob.pose.pos);
        let [x, _, z] = origin;
        let mut nearest = None;
        let mut fallback = None;
        for cx in (x - 20) >> 4..=(x + 20) >> 4 {
            for cz in (z - 20) >> 4..=(z + 20) >> 4 {
                let key = ChunkPos::new(cx, cz);
                let Some(entries) = self.terrain.get(&key).and_then(|c| c.block_entities().ok())
                else {
                    continue;
                };
                for tag in entries {
                    let Tag::Compound(fields) = tag else {
                        continue;
                    };
                    if !matches!(fields.get("id"),Some(Tag::String(id)) if *id=="minecraft:beehive")
                    {
                        continue;
                    }
                    let (Some(&Tag::Int(a)), Some(&Tag::Int(b)), Some(&Tag::Int(c))) =
                        (fields.get("x"), fields.get("y"), fields.get("z"))
                    else {
                        continue;
                    };
                    let pos = [a, b, c];
                    let d = distance(center(pos), center(origin));
                    if d > 400.
                        || !self.sim.can_enter_hive(self.chunks, pos)
                        || hives::fire_near(self.chunks, pos)
                    {
                        continue;
                    }
                    let slot = if mob.bee.excluded.contains(&pos) {
                        &mut fallback
                    } else {
                        &mut nearest
                    };
                    if slot.is_none_or(|(best, _)| d < best) {
                        *slot = Some((d, pos));
                    }
                }
            }
        }
        if nearest.is_none() && fallback.is_some() {
            mob.bee.excluded.clear();
        }
        nearest.or(fallback).map(|(_, pos)| pos)
    }

    fn pollinate(&self, mob: &mut Mob, random: &mut LegacyRandomSource, rain: bool) -> Move {
        if mob.bee.pollinating == 0 {
            if rain || mob.bee.nectar || mob.bee.flower_delay != 0 {
                return None;
            }
            let Some(flower) = self.nearby_flower(mob) else {
                mob.bee.flower_delay = random.next_int_inclusive(20, 60) as u8;
                return None;
            };
            mob.bee.flower = Some(flower);
            mob.bee.ticks_without_nectar = 0;
            mob.bee.success = 0;
            mob.bee.last_buzz = 0;
            mob.bee.hover = None;
        }
        let flower = mob.bee.flower?;
        mob.bee.pollinating += 1;
        if rain
            || mob.bee.pollinating > 600
            || !self.flower(flower)
            || (mob.bee.success > 400 && random.next_float() >= 0.2)
        {
            if mob.bee.pollinating > 600 || !self.flower(flower) {
                mob.bee.flower = None;
            }
            mob.bee.nectar = mob.bee.success > 400;
            mob.bee.pollinating = 0;
            mob.bee.flower_delay = 200;
            mob.bee.hover = None;
            return None;
        }
        let mut target = center(flower);
        target[1] = f64::from(flower[1]) + f64::from(0.6f32);
        if distance(mob.pose.pos, target) > 1. {
            mob.bee.hover = Some(target);
            return self.navigate(mob, target, 0.35);
        }
        mob.bee.success += 1;
        let mut hover = mob.bee.hover.unwrap_or(target);
        let arrived = distance(mob.pose.pos, hover) <= 0.01;
        let shuffle = arrived && random.next_bounded(25) == 0;
        if shuffle {
            for axis in [0, 2] {
                hover[axis] = target[axis] + f64::from((random.next_float() * 2. - 1.) / 3.);
            }
        }
        mob.bee.hover = Some(hover);
        if random.next_float() < 0.05 && mob.bee.success > mob.bee.last_buzz + 60 {
            mob.bee.last_buzz = mob.bee.success;
            self.sim
                .play_sound("minecraft:entity.bee.pollinate", 6, mob.pose.pos, 1., 1.);
        }
        (!arrived || shuffle).then_some((hover, 0.35))
    }

    fn valid_hive(&self, mob: &Mob, hive: Cell) -> bool {
        distance(mob.pose.pos, center(hive)) < 48. * 48.
            && hives::hive_has_space(self.chunks, hive).is_some()
    }

    fn validate_hive_memory(&self, mob: &mut Mob) {
        if mob.ticks % 20 == 0
            && let Some(hive) = mob.bee.hive
            && !self.valid_hive(mob, hive)
        {
            mob.bee.hive = None;
            mob.bee.travelling = 0;
        }
    }

    fn goal(
        &self,
        mob: &mut Mob,
        goal: Option<(Point, Point)>,
        random: &mut LegacyRandomSource,
    ) -> Move {
        let rain = *self.rain.get_or_init(|| self.sim.is_raining());
        let stay = *self.stay.get_or_init(|| self.sim.bees_stay_inside());
        let willing = !mob.bee.stung
            && mob.bee.cannot_enter <= 0
            && mob.bee.pollinating == 0
            && (stay || mob.bee.nectar || mob.bee.ticks_without_nectar > 3600)
            && mob
                .bee
                .hive
                .is_none_or(|hive| !hives::fire_near(self.chunks, hive));
        if willing
            && !mob.has_leash()
            && let Some(hive) = mob.bee.hive
            && distance(mob.pose.pos, center(hive)) < 4.
        {
            if self.sim.can_enter_hive(self.chunks, hive) {
                mob.bee.request_entry = true;
                return None;
            }
            if hives::hive_has_space(self.chunks, hive) == Some(false) {
                mob.bee.hive = None;
                mob.bee.travelling = 0;
            }
        }
        if mob.ticks.wrapping_add(mob.id) & 1 == 0
            && mob.bee.nectar
            && mob.bee.crops < 10
            && mob.bee.hive.is_some_and(|hive| self.valid_hive(mob, hive))
            && random.next_float() >= 0.3
            && random.next_bounded(15) == 0
        {
            mob.bee.grow_crops = true;
        }
        // TemptGoal and FollowParentGoal only submit navigation updates on
        // selector ticks. Retain the last destination between those updates.
        if let Some((position, _)) = goal {
            mob.bee.follow = Some(position);
        } else if mob.brain.tempted.is_none()
            && mob.brain.parent.is_none()
            && mob.brain.mate.is_none()
        {
            mob.bee.follow = None;
        }
        if let Some(dest) = mob.bee.follow {
            if mob.bee.pollinating > 0 {
                mob.bee.nectar = mob.bee.success > 400;
                mob.bee.pollinating = 0;
                mob.bee.flower_delay = 200;
            }
            if mob.brain.tempted.is_some() && distance(mob.pose.pos, dest) < 6.25 {
                return None;
            }
            return self.navigate(mob, dest, if mob.brain.mate.is_some() { 1. } else { 1.25 });
        }
        if mob.hurt_ticks == 9 && mob.bee.pollinating > 0 {
            mob.bee.pollinating = 0;
            mob.bee.flower_delay = 200;
        }
        if !willing || mob.bee.hive.is_none() {
            let pollinating = self.pollinate(mob, random, rain);
            if pollinating.is_some() || mob.bee.pollinating != 0 {
                return pollinating;
            }
        }
        if willing && !mob.has_leash() {
            if mob.bee.hive.is_none() && mob.bee.hive_delay == 0 {
                mob.bee.hive_delay = 200;
                mob.bee.hive = self.home(mob);
            }
            if let Some(home) = mob.bee.hive {
                mob.bee.travelling += 1;
                if mob.bee.travelling <= 2400 {
                    return self.navigate(mob, center(home), 1.);
                }
                if mob.bee.excluded.len() == 3 {
                    mob.bee.excluded.remove(0);
                }
                mob.bee.excluded.push(home);
                mob.bee.hive = None;
                mob.bee.hive_delay = 200;
            }
        }
        mob.bee.travelling = 0;
        if !stay
            && !mob.bee.nectar
            && mob.bee.ticks_without_nectar > 600
            && let Some(flower) = mob.bee.flower
        {
            let d = distance(mob.pose.pos, center(flower));
            if d >= 48. * 48. || !self.flower(flower) {
                mob.bee.flower = None;
            } else if d > 4. {
                return self.navigate(mob, center(flower), 1.);
            }
        }
        self.wander(mob, random)
    }

    pub(super) fn steer(
        &self,
        mob: &mut Mob,
        goal: Option<(Point, Point)>,
        players: &[crate::mobs::Target],
        live: &TickWorld,
        decisions: &super::targeting::Decisions<'_>,
    ) -> ([f32; 2], bool, Option<Strike>) {
        self.validate_hive_memory(mob);
        let previous = mob.brain.prey;
        let foe = self.enemy(mob, players, live);
        let foe = decisions.opponent(mob, previous, foe);
        let mut random = mob.brain.rng();
        let (point, strike) = if let Some(target) = foe {
            self.attack(mob, target)
        } else if mob.bee.anger_end > 0 {
            // BaseBeeGoal suspends noncombat goals until anger expires.
            (None, None)
        } else {
            (self.goal(mob, goal, &mut random), None)
        };
        let [water, lava] = mob.immersion(&self.sim.registry, self.block);
        let float = (water > mob.fluid_jump_threshold() || lava > 0.) && random.next_float() < 0.8;
        mob.brain.random = random.state().seed;
        let input = mob.fly_to(point);
        if let Some(target) = foe {
            mob.face_player(target, false);
        }
        (input, float, strike)
    }
}

#[test]
fn bee_keeps_a_full_or_unsafe_hive_until_the_entry_goal_rejects_it() -> io::Result<()> {
    use crate::chunk::{Hive, Occupant};
    use crate::play::{CENTER, Roster, World, time};

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), Default::default())?;
    world.registry = Some(registry.clone());
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &Default::default(),
        false,
    )?;
    let (_view, _) = world.watch(CENTER)?;
    let simulation = world.mobs.clone();
    world.call(CENTER, move |chunks| -> io::Result<()> {
        let sim = simulation.get().unwrap();
        let pos = [40, 75, 40];
        let mut bee = Mob::new(
            2,
            Kind::Bee,
            EntityPose {
                pos: [44.5, 75.5, 40.5],
                ..Default::default()
            },
            true,
        )?;
        let full = Hive {
            bees: vec![Occupant::capture(&bee); 3],
            flower: None,
        };
        let data = &chunks[&CENTER].chunk;
        {
            let mut chunk = data.write().unwrap();
            let chunk = Arc::make_mut(&mut chunk);
            chunk
                .set_block(40, 75, 40, BlockState::new("minecraft:bee_nest"))
                .map_err(io::Error::other)?;
            chunk.set_hive(pos, &full)?;
        }
        bee.ticks = 20;
        bee.bee.hive = Some(pos);
        bee.bee.hive_delay = 100;
        bee.bee.nectar = true;
        let seed = (0..100_000)
            .find(|&seed| {
                let mut random = LegacyRandomSource::new(seed);
                random.next_float() >= 0.3 && random.next_bounded(15) == 0
            })
            .unwrap();
        let run_goal = |bee: &mut Mob| {
            let terrain = HashMap::from([(CENTER, data.read().unwrap().clone())]);
            let flight = Flight::new(sim, chunks, &terrain, &|_, _, _| None);
            flight.validate_hive_memory(bee);
            flight.goal(bee, None, &mut LegacyRandomSource::new(seed));
        };

        run_goal(&mut bee);
        assert_eq!(bee.bee.hive, Some(pos));
        assert!(bee.bee.grow_crops);
        assert!(!bee.bee.request_entry);

        bee.pose.pos = [41.5, 75.5, 40.5];
        Arc::make_mut(&mut data.write().unwrap())
            .set_block(40, 76, 40, BlockState::new("minecraft:fire"))
            .map_err(io::Error::other)?;
        bee.bee.grow_crops = false;
        run_goal(&mut bee);
        assert_eq!(bee.bee.hive, Some(pos));
        assert!(bee.bee.grow_crops);
        assert!(!bee.bee.request_entry);

        Arc::make_mut(&mut data.write().unwrap())
            .set_block(40, 76, 40, BlockState::new("minecraft:air"))
            .map_err(io::Error::other)?;
        run_goal(&mut bee);
        assert_eq!(bee.bee.hive, None);
        assert!(!bee.bee.request_entry);

        Arc::make_mut(&mut data.write().unwrap()).set_hive(pos, &Hive::default())?;
        bee.bee.hive = Some(pos);
        run_goal(&mut bee);
        assert!(bee.bee.request_entry);

        Arc::make_mut(&mut data.write().unwrap()).remove_hive(pos)?;
        bee.bee.request_entry = false;
        run_goal(&mut bee);
        assert_eq!(bee.bee.hive, None);
        assert!(!bee.bee.request_entry);
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}
