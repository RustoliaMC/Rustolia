//! The owner, sitting pose and deferred teleport come from TamableAnimal.
//! Airborne wandering uses the same bounded loaded-cell path as bees.
use super::*;
use crate::play::world::farming::precipitation::with_level_random;
use crate::registry::CollisionBox;

impl Mob {
    pub(in crate::play::world::mobs) fn finalize_parrot(&mut self, random: &mut impl RandomSource) {
        self.parrot_variant = random.next_bounded(5) as u8;
        let _ = random.triangle(0., 0.11485000000000001);
        self.gear.left = random.next_float() < 0.05;
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn parrot_ambient(
        &self,
        pos: Point,
        source: u8,
        random: &mut impl RandomSource,
    ) {
        // Two entries map to spider, and the happy ghast maps to the empty event.
        const CALLS: &[&str] = &[
            "blaze",
            "bogged",
            "breeze",
            "camel_husk",
            "spider",
            "creaking",
            "creeper",
            "drowned",
            "elder_guardian",
            "ender_dragon",
            "endermite",
            "evoker",
            "ghast",
            "",
            "guardian",
            "hoglin",
            "husk",
            "illusioner",
            "magma_cube",
            "parched",
            "phantom",
            "piglin",
            "piglin_brute",
            "pillager",
            "ravager",
            "shulker",
            "silverfish",
            "skeleton",
            "slime",
            "spider",
            "stray",
            "vex",
            "vindicator",
            "warden",
            "witch",
            "wither",
            "wither_skeleton",
            "zoglin",
            "zombie",
            "zombie_horse",
            "zombie_nautilus",
            "zombie_villager",
        ];
        let imitation;
        let call = if self.difficulty() != Difficulty::Peaceful && random.next_bounded(1000) == 0 {
            let name = CALLS[random.next_bounded(CALLS.len() as i32) as usize];
            if name.is_empty() {
                "minecraft:intentionally_empty"
            } else {
                imitation = format!("minecraft:entity.parrot.imitate.{name}");
                &imitation
            }
        } else {
            "minecraft:entity.parrot.ambient"
        };
        self.play_sound(
            call,
            source,
            pos,
            1.,
            (random.next_float() - random.next_float()) * 0.2 + 1.,
        );
    }
    pub(in crate::play::world::mobs) fn imitate<'a>(
        &self,
        location: Point,
        mut area: CollisionBox,
        source: u8,
        nearby: impl Iterator<Item = &'a Mob>,
    ) -> io::Result<bool> {
        with_level_random(|random| {
            if random.next_bounded(2) != 0 {
                return Ok(false);
            }
            area.min = area.min.map(|coord| coord - 20.);
            area.max = area.max.map(|coord| coord + 20.);
            let choices: Vec<_> = nearby
                .filter(|other| {
                    let kind = other.kind;
                    (kind == Kind::Shulker
                        || kind.hostile()
                            && !matches!(kind, Kind::Enderman | Kind::ZombifiedPiglin))
                        && area.intersects(&other.body(other.pose.pos))
                })
                .collect();
            if choices.is_empty() {
                return Ok(false);
            }
            let other = choices[random.next_bounded(choices.len() as i32) as usize];
            if other.silent {
                return Ok(false);
            }
            let name = if other.kind == Kind::CaveSpider {
                "spider"
            } else {
                other.kind.id().trim_start_matches("minecraft:")
            };
            self.play_sound(
                &format!("minecraft:entity.parrot.imitate.{name}"),
                source,
                location,
                0.7,
                (random.next_float() - random.next_float()) * 0.2 + 1.,
            );
            Ok(true)
        })
    }
}

impl Flight<'_> {
    fn perch(&self, origin: Cell) -> Option<Point> {
        let [a, b, c] = origin;
        // BlockPos.betweenClosed advances X first, then Y, then Z.
        for z in c - 3..=c + 3 {
            for y in b - 6..=b + 6 {
                for x in a - 3..=a + 3 {
                    if [x, y, z] == origin {
                        continue;
                    }
                    let Some(state) =
                        (self.block)(x, y - 1, z).and_then(|id| self.sim.registry.block_state(id))
                    else {
                        continue;
                    };
                    if (["_leaves", "_log", "_wood", "_hyphae"]
                        .iter()
                        .any(|suffix| state.name.ends_with(*suffix))
                        || matches!(
                            state.name.as_str(),
                            "minecraft:crimson_stem"
                                | "minecraft:warped_stem"
                                | "minecraft:stripped_crimson_stem"
                                | "minecraft:stripped_warped_stem"
                        ))
                        && (0..2).all(|dy| {
                            (self.block)(x, y + dy, z)
                                .and_then(|id| self.sim.registry.block_state(id))
                                .is_some_and(|b| {
                                    matches!(
                                        b.name.as_str(),
                                        "minecraft:air"
                                            | "minecraft:cave_air"
                                            | "minecraft:void_air"
                                    )
                                })
                        })
                    {
                        return Some([f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5]);
                    }
                }
            }
        }
        None
    }

    pub(in crate::play::world::mobs) fn parrot(
        &self,
        mob: &mut Mob,
        owner: Option<(Point, Point)>,
        groups: &[(ChunkPos, Arc<Vec<Mob>>)],
    ) -> io::Result<[f32; 2]> {
        let pos = mob.pose.pos;
        if with_level_random(|r| Ok(r.next_bounded(400) == 0))? && !mob.silent {
            self.sim.imitate(
                pos,
                mob.body(pos),
                6,
                groups.iter().flat_map(|(_, group)| group.iter()),
            )?;
        }
        if !mob.pose.grounded && mob.pose.motion[1] < 0. {
            mob.pose.motion[1] *= 0.6;
        }
        if mob.hurt_ticks == 9 {
            mob.brain.panic = 40;
            mob.bee.wander = None;
        }
        let mut random = mob.brain.rng();
        let [water, lava] = mob.immersion(&self.sim.registry, self.block);
        let target = if water > mob.fluid_jump_threshold() || lava > 0. {
            Some(([pos[0], pos[1] + 1., pos[2]], 1.))
        } else if mob.brain.panic > 0 {
            mob.brain.panic -= 1;
            self.wander(mob, &mut random).map(|(p, _)| (p, 1.25))
        } else if mob.wolf.sit_goal == Some(true) || mob.wolf.teleport.is_some() {
            mob.bee.wander = None;
            None
        } else if let Some((mut goal, _)) = owner {
            mob.bee.wander = None;
            goal[1] += 0.7;
            self.navigate(mob, goal, 1.)
        } else {
            if mob.bee.wander.is_none() && random.next_bounded(120) == 0 {
                mob.bee.wander = if random.next_float() >= 0.001 {
                    self.perch(cell(pos))
                } else {
                    None
                };
                if mob.bee.wander.is_none() {
                    let [x, y, z] = cell(pos);
                    mob.bee.wander = (0..10).find_map(|_| {
                        let hope = [
                            x + random.next_int_inclusive(-8, 8),
                            y + random.next_int_inclusive(-4, 4),
                            z + random.next_int_inclusive(-8, 8),
                        ];
                        self.free(hope).then(|| center(hope))
                    });
                }
                mob.brain.cooldown = 100;
            }
            if mob.bee.wander.is_none() && mob.ticks.wrapping_add(mob.id) % 10 == 0 {
                if let Some(destination) = groups
                    .iter()
                    .flat_map(|(_, g)| g.iter())
                    .find(|other| {
                        other.kind != Kind::Parrot
                            && other.health > 0.
                            && (9.0..=49.0).contains(&distance(other.pose.pos, pos))
                    })
                    .map(|other| other.pose.pos)
                {
                    mob.bee.wander = Some(destination);
                    mob.brain.cooldown = 10;
                }
            }
            if let Some(point) = mob.bee.wander {
                mob.brain.cooldown -= 1;
                let reached = if mob.brain.cooldown < 10 { 9. } else { 0.5 };
                if mob.brain.cooldown <= 0 || distance(pos, point) <= reached {
                    mob.bee.wander = None;
                    None
                } else {
                    self.navigate(mob, point, 1.)
                }
            } else {
                None
            }
        };
        mob.brain.random = random.state().seed;
        Ok(mob.fly_to(target))
    }
}
