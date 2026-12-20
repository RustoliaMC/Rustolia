//! Witch.aiStep runs before target selection, even during a raid march.
use super::*;
use crate::effects::{ActiveEffects, Details, Kind as Effect};
use crate::play::{HitMob, WitchAction, roster::WitchTarget};
use crate::player_data::Item;
use crate::thrown::{Kind as Projectile, Thrown};

impl Goals<'_> {
    pub(super) fn witch_target(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        decisions: &targeting::Decisions<'_>,
    ) -> io::Result<Option<Target>> {
        self.drink(mob, chunks)?;
        let w = mob.brain.witch.as_deref_mut().unwrap();
        w.heal_delay = w.heal_delay.saturating_sub(1);
        let previous = w.friendly;
        let ready = w.heal_delay == 0;
        let mut random = mob.brain.rng();
        let search = previous.is_none()
            && ready
            && select(mob)
            && random.next_boolean()
            && mob
                .brain
                .raid
                .and_then(|r| self.sim.raid_destination(r))
                .is_some();
        mob.brain.random = random.state().seed;
        // HurtByTarget outranks the healing goal. Healing targets are all
        // visible non-witch raiders, even those currently at full health.
        if (previous.is_some() || search)
            && !(mob.hurt_ticks >= 8 && mob.attacker.is_some())
            && let Some((friend, _, visible)) = self
                .nearby(mob.pose.chunk())
                .filter(|m| {
                    m.kind.raider() && m.kind != Kind::Witch && previous.is_none_or(|id| id == m.id)
                })
                .filter_map(|m| {
                    let d = distance(mob.pose.pos, m.pose.pos);
                    if d > 256. || !self.live.owns(m.pose.chunk()) {
                        return None;
                    }
                    let seen = self.visible(mob, m.eyes());
                    (seen || (previous.is_some() && mob.brain.unseen_ticks < 60))
                        .then(|| (target(m), d, seen))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            if previous.is_none() {
                let w = mob.brain.witch.as_deref_mut().unwrap();
                w.friendly = Some(friend.id);
                w.heal_delay = 100; // reducedTickDelay(200)
                mob.brain.path.clear();
                mob.brain.target = None;
            }
            mob.brain.prey = Some(friend.id);
            mob.brain.unseen_ticks = if visible {
                0
            } else {
                mob.brain.unseen_ticks.saturating_add(1)
            };
            return Ok(Some(friend));
        }
        if previous.is_some() {
            mob.brain.prey = None;
            mob.brain.witch.as_deref_mut().unwrap().friendly = None;
            mob.brain.target = None;
            mob.brain.path.clear();
        }
        let enemy = self.enemy(mob, decisions);
        if enemy.is_none() {
            let w = mob.brain.witch.as_deref_mut().unwrap();
            w.attack_time = 0;
            w.see_time = 0;
            mob.brain.pursuing = false;
        }
        Ok(enemy)
    }

    fn drink(&self, mob: &mut Mob, chunks: &Chunks) -> io::Result<()> {
        let mut random = mob.brain.rng();
        let w = mob.brain.witch.as_deref_mut().unwrap();
        if let Some(left) = w.drinking {
            // usingTime-- <= 0; clear the visible hand before calling Paper.
            w.drinking = left.checked_sub(1);
            if left == 0
                && let Some(stack) = w.potion.take()
                && let Some(stack) =
                    self.sim
                        .witch_potion(chunks, mob, WitchAction::Consume, None, &stack)
                && let Some(name) = stack.potion()
                && let Some(effects) = self.sim.potions.as_deref().and_then(|b| b.effects(&name))
                && ActiveEffects::supports(effects)
            {
                // Unlike a splash, this installs even instant health as a
                // one-tick active effect, applied by the next living tick.
                for effect in effects {
                    let Some(kind) = Effect::lookup(&effect.effect) else {
                        continue;
                    };
                    mob.effects.give(
                        kind,
                        Details {
                            duration: effect.duration,
                            amplifier: effect.amplifier,
                            ambient: effect.ambient,
                            visible: effect.visible,
                            icon: effect.icon,
                        },
                    )?;
                }
            }
        } else if let Some(brewing) = self.sim.potions.as_deref() {
            let fire = mob.fire_ticks > 0
                || (mob.hurt_ticks > 0
                    && matches!(
                        mob.damage_type,
                        "minecraft:in_fire"
                            | "minecraft:campfire"
                            | "minecraft:on_fire"
                            | "minecraft:lava"
                            | "minecraft:hot_floor"
                            | "minecraft:sulfur_cube_hot"
                            | "minecraft:unattributed_fireball"
                            | "minecraft:fireball"
                    ));
            let potion = if random.next_float() < 0.15
                && mob.brain.eyes_in_water
                && mob.effects.get(Effect::WaterBreathing).is_none()
            {
                Some("water_breathing")
            } else if random.next_float() < 0.15
                && fire
                && mob.effects.get(Effect::FireResistance).is_none()
            {
                Some("fire_resistance")
            } else if random.next_float() < 0.05 && mob.health < mob.max_health() {
                Some("healing")
            } else if random.next_float() < 0.5
                && mob.effects.get(Effect::Speed).is_none()
                && let Some(id) = mob.brain.prey
                && let Some(to) = self
                    .players
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.pos)
                    .or_else(|| {
                        self.nearby(mob.pose.chunk())
                            .find(|m| m.id == id)
                            .map(|m| m.pose.pos)
                    })
                && distance(mob.pose.pos, to) > 121.
            {
                Some("swiftness")
            } else {
                None
            };
            if let Some(name) = potion {
                let mut stack = Item::new("minecraft:potion", 1)?;
                stack.set_potion(name, &self.sim.registry)?;
                if let Some(approved) =
                    self.sim
                        .witch_potion(chunks, mob, WitchAction::Ready, None, &stack)
                    && let Some(name) = approved.potion()
                    && brewing.effects(&name).is_some_and(ActiveEffects::supports)
                {
                    let w = mob.brain.witch.as_deref_mut().unwrap();
                    w.potion = Some(Box::new(approved));
                    w.drinking = Some(32);
                    self.sim.play_sound(
                        "minecraft:entity.witch.drink",
                        5,
                        mob.pose.pos,
                        1.,
                        0.8 + random.next_float() * 0.4,
                    );
                }
            }
        }
        if random.next_float() < 7.5e-4 {
            let w = mob.brain.witch.as_deref_mut().unwrap();
            w.particles = w.particles.wrapping_add(1);
        }
        mob.brain.random = random.state().seed;
        Ok(())
    }

    pub(super) fn witch_attack(
        &self,
        mob: &mut Mob,
        chunks: &Chunks,
        prey: Option<Target>,
    ) -> io::Result<Steering> {
        let Some(enemy) = prey else {
            return Ok(mob.steer(&self.sim.registry, self.block, self.players, None));
        };
        let visible = mob.brain.unseen_ticks == 0;
        let w = mob.brain.witch.as_deref_mut().unwrap();
        w.see_time = if visible {
            w.see_time.saturating_add(1)
        } else {
            0
        };
        let chase = distance(mob.pose.pos, enemy.pos) > 100. || w.see_time < 5;
        // RangedAttackGoal restarts its interval on the tick after a missed
        // sight check. Drinking skips the throw but still spends the interval.
        let shoot = w.attack_time == 1 && visible;
        w.attack_time = if w.attack_time == 0 || shoot {
            60
        } else {
            w.attack_time - 1
        };
        if shoot && !mob.witch_drinking() {
            self.throw_potion(chunks, mob, enemy)?;
            mob.brain.no_action_time = 0;
        }
        mob.brain.pursuing = true;
        let steering = if chase {
            mob.steer(
                &self.sim.registry,
                self.block,
                &[],
                Some((enemy.pos, eye(enemy))),
            )
        } else {
            mob.brain.target = None;
            mob.brain.path.clear();
            let [water, lava] = mob.immersion(&self.sim.registry, self.block);
            let mut random = mob.brain.rng();
            let jump = (water > 0.4 || lava > 0.) && random.next_float() < 0.8;
            mob.brain.random = random.state().seed;
            ([0.; 2], jump, None)
        };
        mob.face_player(enemy, false);
        Ok(steering)
    }

    fn throw_potion(&self, chunks: &Chunks, mob: &mut Mob, enemy: Target) -> io::Result<()> {
        let key = mob.pose.chunk();
        if !chunks
            .get(&key)
            .is_some_and(|cell| cell.editable && !cell.copied && self.live.owns(key))
        {
            return Ok(());
        }
        let (conditions, motion, other) =
            if let Some((flags, v)) = self.sim.players.witch_target(enemy.id, self.live) {
                (flags, v, None)
            } else if let Some(m) = self
                .nearby(key)
                .find(|m| m.id == enemy.id && self.live.owns(m.pose.chunk()))
            {
                (
                    WitchTarget {
                        healthy: m.health >= 8.,
                        slowed: m.effects.get(Effect::Slowness).is_some(),
                        poisoned: m.effects.get(Effect::Poison).is_some(),
                        weak: m.effects.get(Effect::Weakness).is_some(),
                    },
                    m.pose.motion,
                    Some(m),
                )
            } else {
                return Ok(());
            };
        let dx = enemy.pos[0] + motion[0] - mob.pose.pos[0];
        let dz = enemy.pos[2] + motion[2] - mob.pose.pos[2];
        let d = (dx * dx + dz * dz).sqrt();
        let dy = enemy.eye - f64::from(1.1f32) - mob.pose.pos[1];
        let mut random = mob.brain.rng();
        let potion = if let Some(ally) = other.filter(|m| m.kind.raider()) {
            mob.brain.prey = None;
            mob.brain.witch.as_deref_mut().unwrap().friendly = None;
            if ally.health <= 4. {
                "healing"
            } else {
                "regeneration"
            }
        } else if d >= 8. && !conditions.slowed {
            "slowness"
        } else if conditions.healthy && !conditions.poisoned {
            "poison"
        } else if d <= 3. && !conditions.weak && random.next_float() < 0.25 {
            "weakness"
        } else {
            "harming"
        };
        mob.brain.random = random.state().seed;
        let mut item = Item::new("minecraft:splash_potion", 1)?;
        item.set_potion(potion, &self.sim.registry)?;
        let hit = other.map(|m| HitMob {
            uuid: m.uuid,
            kind: m.kind.id(),
            pose: m.pose,
            health: m.health,
        });
        let Some(item) = self
            .sim
            .witch_potion(
                chunks,
                mob,
                WitchAction::Throw,
                Some((enemy.id, hit)),
                &item,
            )
            .filter(|item| Projectile::Splash.supports(item, self.sim.potions.as_deref()))
        else {
            return Ok(());
        };
        let mut noise = crate::random::LegacyRandomSource::new(
            getrandom::u64().map_err(io::Error::other)? as i64,
        );
        let shot = Thrown::witch_potion(
            self.sim.allocate()?,
            mob,
            item,
            [dx, dy + d * 0.2, dz],
            d <= 2.,
            &mut noise,
        )?;
        if self.sim.wind_launch(chunks, &shot, Some(mob)) {
            let mut flight = thrown::Flight::new(shot, mob.uuid);
            flight.pending_launch = true;
            let mut shots = self.sim.shots.lock().unwrap();
            Arc::make_mut(shots.entry(key).or_default()).push(flight);
        }
        self.sim.play_sound(
            "minecraft:entity.witch.throw",
            5,
            mob.pose.pos,
            1.,
            0.8 + random.next_float() * 0.4,
        );
        mob.brain.random = random.state().seed;
        Ok(())
    }
}
