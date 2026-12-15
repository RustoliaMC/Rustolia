//! Fox and panda goals share the nearby resident and player snapshot with
//! tamable animals. Target changes go through Decisions before striking.
use super::*;
use crate::drops::GroundItem;
use crate::mobs::TargetReason;
use crate::player_data::Item;

impl Pack<'_> {
    pub(super) fn observed(&self, mob: &Mob, p: Target) -> bool {
        crate::targeting::clear_path(
            &self.sim.registry,
            mob.eyes(),
            [p.pos[0], p.eye, p.pos[2]],
            |[x, y, z]| (self.block)(x, y, z),
        ) == Some(true)
    }
    pub(in crate::play::world::mobs) fn wild_animal(
        &self,
        mob: &mut Mob,
        bright: bool,
        ground: &ground::Ground,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<Option<Target>> {
        let pos = mob.pose.pos;
        let baby = mob.baby();
        let [water, lava] = mob.immersion(&self.sim.registry, self.block);
        let wet = water > 0. || lava > 0.;
        let choose = mob.ticks <= 1 || mob.ticks.wrapping_add(mob.id) & 1 == 0;
        let mut random = mob.brain.rng();
        let panda = mob.kind == Kind::Panda;
        let worried = mob.panda.as_ref().is_some_and(|p| p.variant() == 2);
        let defend = mob.fox.as_ref().and_then(|fox| {
            let online = self.online.get_or_init(|| self.sim.players.shot_owners());
            fox.trusted
                .into_iter()
                .flatten()
                .filter_map(|uuid| online.get(&uuid))
                .find_map(|id| {
                    self.sim
                        .players
                        .owner_threat(*id, self.sim.clock.game_time())
                })
        });
        let mut enemy = None;
        let mut danger = None;
        let mut closest = f64::INFINITY;
        let mut priority = (u8::MAX, f64::INFINITY);
        let angry = if panda && mob.hurt_ticks == 9 {
            mob.attacker
        } else {
            None
        };
        let mut alert = false;
        for &p in self.players {
            let d = distance(pos, p.pos);
            if !p.vulnerable || d > 256. || !self.local(p) {
                continue;
            }
            let threatening = Some(p.id) == angry || panda && Some(p.id) == mob.brain.prey;
            if !threatening && (d >= 64. || panda && !worried) {
                continue;
            }
            let Some(uuid) = self.sim.players.shot_player(p.id, self.live) else {
                continue;
            };
            if mob.fox.as_ref().is_some_and(|fox| fox.trusts(uuid)) {
                continue;
            }
            if !self.observed(mob, p) {
                continue;
            }
            if threatening && self.sim.difficulty() != Difficulty::Peaceful {
                priority = (0, d);
                enemy = Some(p);
            } else if (panda || p.tempt_range > 8.) && d < closest {
                danger = Some(p.pos);
                closest = d;
                alert = true;
            }
        }
        let hunt = mob.fox.as_ref().is_some_and(|f| !f.sleeping())
            && choose
            && random.next_bounded(5) == 0;
        let mut stalkable = false;
        let mut company = false;
        for other in self.groups.iter().flat_map(|(_, g)| g.iter()) {
            if other.id == mob.id || other.health <= 0. {
                continue;
            }
            let d = distance(pos, other.pose.pos);
            if d > 1024. {
                continue;
            }
            if panda && other.kind == Kind::Panda && other.in_love > 0 && other.age == 0 && d <= 64.
            {
                company = true;
            }
            let protect = defend == Some((other.id, other.uuid));
            let rank = if protect || angry == Some(other.id) {
                0
            } else if mob.brain.prey == Some(other.id) {
                1
            } else if hunt
                && matches!(
                    other.kind,
                    Kind::Chicken | Kind::Rabbit | Kind::Cod | Kind::Salmon | Kind::TropicalFish
                )
                || hunt && other.kind == Kind::Turtle && other.baby() && !other.fish.in_water
            {
                let prefer_water = mob.fox.as_ref().is_some_and(|fox| fox.snow);
                if other.kind.fish() == prefer_water {
                    2
                } else {
                    3
                }
            } else {
                u8::MAX
            };
            let avoid = if panda {
                worried && d < 16. && other.kind.hostile()
            } else {
                d < 64.
                    && (other.kind == Kind::PolarBear
                        || other.kind == Kind::Wolf && other.wolf.owner.is_none())
            };
            if rank == u8::MAX && !avoid {
                continue;
            }
            let other_target = super::combat::candidate(other);
            if !self.local(other_target) || !self.observed(mob, other_target) {
                continue;
            }
            if avoid && d < closest {
                danger = Some(other.pose.pos);
                closest = d;
                alert = true;
            }
            if rank != u8::MAX && (rank, d) < priority {
                priority = (rank, d);
                enemy = Some(other_target);
                stalkable = matches!(other.kind, Kind::Chicken | Kind::Rabbit);
            }
        }
        if mob.in_love > 0
            || mob.brain.tempted.is_some()
            || mob.brain.panic > 0
            || mob.hurt_ticks == 9 && !panda
        {
            danger = None;
            enemy = None;
        } else if priority.0 == 0 {
            danger = None;
        } else if danger.is_some() {
            enemy = None;
        }
        mob.brain.avoid_target = danger;
        let next = enemy.map(|p| p.id);
        if mob.brain.prey != next {
            mob.brain.prey = next;
            mob.brain.path.clear();
            mob.brain.target = None;
            mob.brain.pursuing = false;
            mob.brain.retaliating = priority.0 == 0;
            if defend.is_some() && priority.0 == 0 {
                mob.brain.acquisition_reason = Some(TargetReason::TargetAttackedOwner);
            }
        }
        if let Some(fox) = &mut mob.fox {
            let idle = mob.in_love == 0
                && danger.is_none()
                && enemy.is_none()
                && !wet
                && mob.hurt_ticks == 0
                && mob.brain.panic == 0;
            if !idle || !bright || alert {
                fox.flags &= !(32 | 1);
                fox.rest = 0;
            }
            if !mob.pose.grounded && (fox.flags & 16) != 0 {
                fox.flags &= !12;
            } else if mob.pose.grounded {
                fox.flags &= !16;
            }
            if let Some(prey) = enemy
                .filter(|_| stalkable && mob.pose.grounded && priority.1 < 36. && priority.1 > 2.)
            {
                fox.stalk += 1;
                fox.flags |= 12;
                if fox.stalk >= 15 {
                    let dx = prey.pos[0] - pos[0];
                    let dz = prey.pos[2] - pos[2];
                    let d = dx.hypot(dz).max(0.1);
                    mob.pose.motion[0] += 0.8 * dx / d;
                    mob.pose.motion[2] += 0.8 * dz / d;
                    mob.pose.motion[1] += 0.9;
                    fox.flags = (fox.flags & !12) | 16;
                    fox.stalk = 0;
                }
            } else {
                fox.stalk = 0;
                fox.flags &= !12;
            }
            if priority.0 == 0 && defend.is_some() {
                fox.flags |= 128;
            } else if enemy.is_none() {
                fox.flags &= !128;
            }
            if idle && bright && mob.pose.grounded && !fox.sleeping() && mob.brain.path.is_empty() {
                fox.rest += 1;
                if fox.rest >= 100 && choose && random.next_bounded(10) == 0 {
                    let [x, y, z] = pos.map(|v| v.floor() as i32);
                    if (2..=12).any(|dy| {
                        (self.block)(x, y + dy, z)
                            .and_then(|id| self.sim.registry.block_metadata(id))
                            .is_some_and(|b| !b.is_air && !b.has_fluid)
                    }) {
                        fox.flags = 32;
                    }
                }
            }
            fox.since_food = fox.since_food.saturating_add(1);
            if !fox.sleeping()
                && enemy.is_none()
                && mob.pose.grounded
                && let Some(food) = mob
                    .mouth
                    .as_ref()
                    .and_then(|v| self.sim.animal_foods.as_ref()?.get(v))
                    .filter(|e| e.food)
            {
                if fox.since_food > 600 {
                    mob.mouth = food.remainder.clone().map(Box::new);
                    mob.mouth_drop = mob.mouth.is_some();
                    fox.since_food = 0;
                } else if fox.since_food > 560 && random.next_float() < 0.1 {
                    fox.chew = fox.chew.wrapping_add(1);
                    if !mob.silent {
                        self.sim
                            .play_sound("minecraft:entity.fox.eat", 6, pos, 1., 1.)
                    }
                }
            }
        }
        if let Some(p) = &mut mob.panda {
            let variant = p.variant();
            let scared = worried && self.sim.clock.climate().1.is_thundering() && !wet;
            if mob.hurt_ticks > 0 || wet || enemy.is_some() {
                p.flags = 0;
                p.eat = 0;
                p.sneeze = 0;
            }
            p.breeding_delay = (p.breeding_delay - 1).max(0);
            if p.unhappy > 0 {
                if matches!(p.unhappy, 29 | 14) && !mob.silent {
                    self.sim
                        .play_sound("minecraft:entity.panda.cant_breed", 6, pos, 1., 1.)
                }
                p.unhappy -= 1;
            }
            if mob.in_love > 0 && company && p.unhappy == 0 && choose {
                let [x, y, z] = pos.map(|v| v.floor() as i32);
                p.nearby_bamboo = (0..3).any(|dy| {
                    (-7..=7).any(|dx| {
                        (-7..=7).any(|dz| {
                            (self.block)(x + dx, y + dy, z + dz)
                                .and_then(|id| self.sim.registry.block_state(id))
                                .is_some_and(|s| s.name == "minecraft:bamboo")
                        })
                    })
                });
                if !p.nearby_bamboo && p.breeding_delay == 0 {
                    p.unhappy = 32;
                    p.breeding_delay = 600;
                }
            } else if mob.in_love == 0 || !company {
                p.nearby_bamboo = false;
            }
            if scared {
                p.flags = 8;
                p.eat = 0;
            } else if p.flags & 8 != 0 && mob.mouth.is_none() {
                p.flags &= !8;
                p.eat = 0;
            }
            let free = !p.blocked()
                && !wet
                && mob.pose.grounded
                && mob.in_love == 0
                && enemy.is_none()
                && danger.is_none()
                && mob.hurt_ticks == 0;
            if free && choose {
                if baby
                    && ((variant == 5 && random.next_bounded(250) == 1)
                        || random.next_bounded(3000) == 1)
                {
                    p.flags |= 2;
                } else if (baby || variant == 3)
                    && ((variant == 3 && random.next_bounded(30) == 1)
                        || random.next_bounded(250) == 1)
                {
                    p.flags |= 4;
                    p.roll = 0;
                } else if !baby && mob.mouth.is_some() {
                    p.flags |= 8;
                } else if variant == 1 && random.next_bounded(200) == 1 {
                    p.flags |= 16;
                }
            }
            if p.flags & 16 != 0 && (random.next_bounded(1000) == 1 || mob.in_love > 0) {
                p.flags &= !16;
            }
            if p.flags & 4 != 0 {
                p.roll += 1;
                if p.roll > 32 {
                    p.flags &= !4;
                } else if p.roll == 1 {
                    let (sin, cos) = crate::physics::sin_cos_degrees(mob.pose.rotation[0]);
                    let scale = if baby { 0.1 } else { 0.2 };
                    p.roll_delta = [
                        mob.pose.motion[0] - f64::from(sin) * scale,
                        mob.pose.motion[2] + f64::from(cos) * scale,
                    ];
                    mob.pose.motion = [p.roll_delta[0], 0.27, p.roll_delta[1]];
                } else if matches!(p.roll, 7 | 15 | 23) {
                    mob.pose.motion[0] = 0.;
                    mob.pose.motion[2] = 0.;
                    if mob.pose.grounded {
                        mob.pose.motion[1] = 0.27;
                    }
                } else {
                    mob.pose.motion[0] = p.roll_delta[0];
                    mob.pose.motion[2] = p.roll_delta[1];
                }
            }
            if p.flags & 2 != 0 {
                p.sneeze += 1;
                if p.sneeze == 1 && !mob.silent {
                    self.sim
                        .play_sound("minecraft:entity.panda.pre_sneeze", 6, pos, 1., 1.);
                }
                if p.sneeze > 20 {
                    p.flags &= !2;
                    p.sneeze = 0;
                    if !mob.silent {
                        self.sim
                            .play_sound("minecraft:entity.panda.sneeze", 6, pos, 1., 1.);
                    }
                    if self.sim.clock.rules().mob_drops
                        && let Some(world) = self.sim.gateway_world.get().and_then(|w| w.upgrade())
                        && world.treasure.panda_sneeze()?
                    {
                        drops.extend(ground.prepare(
                            self.chunks,
                            ground::Source::Mob(pos),
                            vec![Item::new("minecraft:slime_ball", 1)?],
                        )?);
                    }
                }
            } else if !baby
                && !p.blocked()
                && !wet
                && mob.pose.grounded
                && self.groups.iter().flat_map(|(_, g)| g.iter()).any(|m| {
                    m.panda.as_ref().is_some_and(|p| p.sneeze == 20)
                        && distance(pos, m.pose.pos) < 100.
                })
            {
                mob.pose.motion[1] = 0.42;
            }
            if p.flags & 8 != 0 && !scared && mob.mouth.is_some() {
                if p.eat == 0 && random.next_bounded(80) == 1 {
                    p.eat = 1;
                }
                if p.eat > 0 {
                    if p.eat % 5 == 0 && !mob.silent {
                        self.sim.play_sound(
                            "minecraft:entity.panda.eat",
                            6,
                            pos,
                            0.5 + 0.5 * random.next_bounded(2) as f32,
                            (random.next_float() - random.next_float()) * 0.2 + 1.,
                        );
                    }
                    if p.eat > 80 && random.next_bounded(20) == 1 {
                        if p.eat > 100 {
                            mob.mouth = None;
                            mob.mouth_drop = false;
                            p.flags &= !8;
                        }
                        p.eat = 0;
                    } else {
                        p.eat += 1;
                    }
                }
            }
        }
        mob.brain.random = random.state().seed;
        Ok(enemy)
    }
}
