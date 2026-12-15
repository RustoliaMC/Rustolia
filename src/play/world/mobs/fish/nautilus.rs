//! Owner-local NautilusAi and ZombieNautilusAi. ChargeAttack commits to
//! the initial vector and can collide with a different target en route.
use super::*;
use crate::effects::Kind as Buff;
use crate::play::roster::MobContact;

fn target(m: &Mob) -> Target {
    Target {
        id: m.id,
        pos: m.pose.pos,
        eye: m.eyes()[1],
        body: m.body(m.pose.pos),
        lures: 0,
        tempt_range: 0.,
        vulnerable: !m.invulnerable,
    }
}

pub(super) fn power(mob: &Mob) -> f64 {
    let speed = if mob.kind == Kind::Nautilus {
        0.6f32
    } else {
        0.5
    };
    let boost =
        f32::from(mob.effects.level(Buff::Speed)) - f32::from(mob.effects.level(Buff::Slowness));
    f64::from(((speed * mob.movement_speed()).clamp(0.2, 2.) + 0.25 * boost) * 2.)
}

impl Schools<'_> {
    fn attacker(&self, mob: &Mob, id: i32) -> Option<[u8; 16]> {
        if id == mob.id {
            return None;
        }
        self.players
            .iter()
            .find(|p| p.id == id && self.local_player(p))
            .and_then(|_| self.sim.players.shot_player(id, self.live))
            .or_else(|| {
                self.nearby(mob.pose.chunk())
                    .find(|m| m.id == id && !m.invulnerable)
                    .map(|m| m.uuid)
            })
    }

    fn charge_target(&self, mob: &mut Mob) -> Option<Target> {
        let pos = mob.pose.pos;
        let focus = mob.brain.prey;
        let anger = mob.nautilus.anger.map(|(id, _)| id);
        let in_water = |t: &Target| self.water(cell(t.pos));
        if focus.is_some() || anger.is_some() {
            let player = self.players.iter().copied().find(|p| {
                self.local_player(p)
                    && focus.map_or_else(
                        || self.sim.players.shot_player(p.id, self.live) == anger && in_water(p),
                        |id| id == p.id,
                    )
            });
            if player.is_some() {
                return player;
            }
            if let Some(m) = self.nearby(mob.pose.chunk()).find(|m| {
                !m.invulnerable
                    && focus.map_or_else(
                        || Some(m.uuid) == anger && self.water(cell(m.pose.pos)),
                        |id| id == m.id,
                    )
            }) {
                return Some(target(m));
            }
            if focus.is_some() {
                return None;
            }
        }
        if mob.nautilus.hunt > 0 {
            return None;
        }
        let mut random = mob.brain.rng();
        mob.nautilus.hunt = random.next_int_inclusive(2400, 3600);
        let hunt = random.next_float() >= 0.5;
        mob.brain.random = random.state().seed;
        if !hunt {
            return None;
        }
        self.nearby(mob.pose.chunk())
            .filter(|m| {
                m.kind == Kind::Pufferfish
                    && m.fish.in_water
                    && !m.invulnerable
                    && self.visible(mob, m)
            })
            .min_by(|a, b| distance(pos, a.pose.pos).total_cmp(&distance(pos, b.pose.pos)))
            .map(target)
    }

    fn charge(&mut self, mob: &mut Mob) -> bool {
        let victim = self.charge_target(mob);
        let pos = mob.pose.pos;
        let Some(t) = victim.filter(|p| {
            distance(pos, p.pos) < 121.
                && crate::targeting::clear_path(
                    &self.sim.registry,
                    mob.eyes(),
                    [p.pos[0], p.eye, p.pos[2]],
                    |[x, y, z]| (self.block)(x, y, z),
                ) == Some(true)
        }) else {
            mob.stop_nautilus_charge();
            return false;
        };
        if mob.nautilus.charge.is_none() {
            mob.start_nautilus_charge(t.pos);
            mob.brain.prey = Some(t.id);
            mob.brain.path.clear();
            if !mob.silent {
                self.sim.play_sound(
                    if mob.kind == Kind::Nautilus {
                        "minecraft:entity.nautilus.dash"
                    } else {
                        "minecraft:entity.zombie_nautilus.dash"
                    },
                    6,
                    pos,
                    1.,
                    1.,
                );
            }
        }
        let Some(charge) = mob.nautilus.charge.as_ref() else {
            return false;
        };
        if distance(pos, charge.start) >= 144. {
            mob.stop_nautilus_charge();
            return false;
        }
        mob.pose.motion = charge.velocity;
        let dx = t.pos[0] - pos[0];
        let dz = t.pos[2] - pos[2];
        let yaw = crate::mobs::aim_degrees(dz, dx) - 90.;
        mob.pose.rotation = [
            yaw,
            -crate::mobs::aim_degrees(t.eye - mob.eyes()[1], dx.hypot(dz)),
        ];
        mob.brain.head_yaw = yaw;
        mob.brain.body_yaw = yaw;
        let bounds = mob.body(pos);
        let hit = self
            .players
            .iter()
            .find(|p| self.local_player(p) && bounds.intersects_entity(&p.body))
            .map(|p| (p.id, true))
            .or_else(|| {
                self.nearby(mob.pose.chunk())
                    .find(|m| {
                        m.id != mob.id
                            && !m.invulnerable
                            && bounds.intersects_entity(&m.body(m.pose.pos))
                    })
                    .map(|m| (m.id, false))
            });
        if let Some((id, player)) = hit
            && mob.passenger() != Some(id)
        {
            let strike = super::axolotl::contact(mob, id);
            if player {
                self.sim
                    .players
                    .mob_contact(MobContact::AttackKnockback(power(mob)), strike);
            } else {
                self.attacks.push(strike);
            }
            mob.stop_nautilus_charge();
        }
        true
    }

    pub(super) fn nautilus(
        &mut self,
        mob: &mut Mob,
        goal: Option<(Point, Point)>,
        select: bool,
    ) -> ([f32; 2], bool, Option<Strike>) {
        let living = mob.kind == Kind::Nautilus;
        let pos = mob.pose.pos;
        mob.fish.in_water = mob.immersion(&self.sim.registry, self.block)[0] > 0.;
        if mob.nautilus.dash > 0 {
            mob.nautilus.dash -= 1;
            if mob.nautilus.dash == 0 && !mob.silent {
                let sound = match (living, mob.brain.eyes_in_water) {
                    (true, true) => "minecraft:entity.nautilus.dash_ready",
                    (true, false) => "minecraft:entity.nautilus.dash_ready_land",
                    (false, true) => "minecraft:entity.zombie_nautilus.dash_ready",
                    (false, false) => "minecraft:entity.zombie_nautilus.dash_ready_land",
                };
                self.sim.play_sound(sound, 6, pos, 1., 1.);
            }
        }
        if let Some(player) = mob.passenger() {
            self.sim.players.mob_contact(
                MobContact::Nautilus(self.sim.clock.game_time() % 40 == 0),
                super::axolotl::contact(mob, player),
            );
        }
        mob.nautilus.hunt = (mob.nautilus.hunt - 1).max(0);
        mob.nautilus.cooldown = (mob.nautilus.cooldown - 1).max(0);
        mob.nautilus.anger = mob
            .nautilus
            .anger
            .and_then(|(id, t)| (t > 1).then_some((id, t - 1)));
        if mob.nautilus.last_hurt != mob.damage_sequence {
            mob.nautilus.last_hurt = mob.damage_sequence;
            if let Some(id) = mob.attacker.and_then(|id| self.attacker(mob, id)) {
                mob.nautilus.anger = Some((id, 400));
            }
            if living {
                mob.brain.panic = 40;
                mob.brain.path.clear();
            }
        }
        if mob.brain.panic > 0 {
            mob.brain.panic -= 1;
        }
        if mob.saddle.is_some() && mob.steer_rider() {
            mob.stop_nautilus_charge();
            return (mob.ridden_input(), false, None);
        }
        mob.brain.controlled = false;
        if !mob.horse.tamed
            && !mob.baby()
            && mob.fish.in_water
            && mob.brain.tempted.is_none()
            && mob.brain.mate.is_none()
            && mob.nautilus.cooldown == 0
            && self.charge(mob)
        {
            mob.brain.flight[1] = 0.;
            mob.fish.speed = 0.;
            return ([0.; 2], false, None);
        }
        mob.stop_nautilus_charge();
        let mut dest = goal.map(|g| g.0);
        if mob.horse.tamed && mob.passenger().is_none() && !mob.has_leash() {
            let radius = if mob.baby() || mob.saddle.is_some() {
                16
            } else {
                32
            };
            let (home, old) = mob.nautilus.home.unwrap_or((cell(pos), radius));
            let delta = distance(pos, center(home));
            if old != radius || delta >= f64::from((radius + 8) * (radius + 8)) {
                mob.nautilus.home = Some((cell(pos), radius));
            } else {
                mob.nautilus.home = Some((home, radius));
                if delta > f64::from(radius * radius) && dest.is_none() {
                    dest = Some(center(home));
                }
            }
        }
        if mob.brain.tempted.is_some()
            && dest.is_some_and(|p| distance(p, pos) < if mob.baby() { 6.25 } else { 12.25 })
        {
            mob.brain.path.clear();
            return (mob.swim_axolotl(None, 0.), false, None);
        }
        let pace = if mob.brain.panic > 0 {
            1.6
        } else if mob.brain.mate.is_some() {
            0.4
        } else if mob.brain.tempted.is_some() {
            if living { 1.3 } else { 0.9 }
        } else {
            1.
        };
        let waypoint = if mob.fish.in_water {
            self.waypoint(mob, dest, select)
        } else {
            None
        };
        (mob.swim_axolotl(waypoint, pace), false, None)
    }
}
