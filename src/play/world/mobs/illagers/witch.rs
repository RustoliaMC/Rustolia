//! Witch.aiStep runs before target selection, even during a raid march.
use super::*;
use crate::consumption::{custom, drink::Bottle};
use crate::effects::{Details, Kind as Effect};
use crate::play::{HitMob, WitchAction, roster::WitchTarget};
use crate::player_data::Item;
use crate::thrown::{Kind as Projectile, Thrown};

fn ready(mob: &mut Mob, stack: Item) {
    let ticks = if stack.components().get(custom::removal::NO_USE).is_some() {
        0
    } else if let Some(value) = stack.components().get(custom::USE)
        && let Some(custom::Component::Use { seconds, .. }) =
            custom::Component::parse(custom::USE, value, None)
    {
        (seconds * 20.) as i32
    } else {
        crate::item_behaviors_inventory::Items::by_name(&stack.id)
            .map_or(0, |item| item.default_instance().use_duration())
    };
    // Witches have a separate ranged interval (attack_time). Use the shared
    // attack delay for any initial ticks beyond the byte-sized drink timer.
    let remaining = u8::try_from(ticks).unwrap_or(u8::MAX);
    mob.brain.attack_delay = ticks - i32::from(remaining);
    let witch = mob.brain.witch.as_deref_mut().unwrap();
    witch.potion = Some(Box::new(stack));
    witch.drinking = Some(remaining);
}

fn finish_drinking(mob: &mut Mob) -> Option<Box<Item>> {
    let witch = mob.brain.witch.as_deref_mut()?;
    let left = witch.drinking?;
    if mob.brain.attack_delay > 0 {
        mob.brain.attack_delay -= 1;
        return None;
    }
    // usingTime-- <= 0. Clear the hand before calling Paper.
    witch.drinking = left.checked_sub(1);
    if left != 0 {
        return None;
    }
    witch.potion.take().filter(|item| item.id == "minecraft:potion")
}

fn splash(approved: Option<Item>, brewing: Option<&crate::brewing::Brewing>) -> Option<Item> {
    let item = approved?;
    Projectile::Splash.supports(&item, brewing).then_some(item)
}

fn consume(
    mob: &mut Mob,
    held: &Item,
    approved: &Item,
    brewing: Option<&crate::brewing::Brewing>,
) -> io::Result<()> {
    let Some(effects) = Bottle::from_item(approved).and_then(|b| b.raw_effects(brewing)) else {
        return Ok(());
    };
    // Paper replaces PotionContents only. The duration scale belongs to
    // the held stack, and even instant effects run on the next living tick.
    let scale = Bottle::duration_scale(held);
    for effect in effects {
        let Some(kind) = Effect::lookup(&effect.effect) else {
            continue;
        };
        let duration = match effect.duration {
            -1 => -1,
            ticks => ((ticks as f32 * scale).floor() as i32).max(1),
        };
        mob.effects.give(
            kind,
            Details {
                duration,
                amplifier: effect.amplifier,
                ambient: effect.ambient,
                visible: effect.visible,
                icon: effect.icon,
            },
        )?;
    }
    Ok(())
}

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
        if mob.witch_drinking() {
            if let Some(held) = finish_drinking(mob)
                && let Some(approved) =
                    self.sim
                        .witch_potion(chunks, mob, WitchAction::Consume, None, &held)
            {
                consume(mob, &held, &approved, self.sim.potions.as_deref())?;
            }
        } else if self.sim.potions.is_some() {
            let fire = mob.fire_ticks > 0
                || (mob.hurt_ticks > 0
                    && crate::armor::tags::DamageTags::new(&self.sim.registry, mob.damage_type)
                        .has("minecraft:is_fire"));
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
                {
                    ready(mob, approved);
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
        let approved = self.sim.witch_potion(
            chunks,
            mob,
            WitchAction::Throw,
            Some((enemy.id, hit)),
            &item,
        );
        let Some(item) = splash(approved, self.sim.potions.as_deref()) else {
            return Ok(());
        };
        let mut noise = crate::random::LegacyRandomSource::new(
            getrandom::u64().map_err(io::Error::other)? as i64,
        );
        let mut shot = Thrown::witch_potion(
            self.sim.allocate()?,
            mob,
            item,
            [dx, dy + d * 0.2, dz],
            d <= 2.,
            &mut noise,
        )?;
        if self.sim.wind_launch(chunks, &mut shot, Some(mob)) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{ActiveEffects, Delivery, Instance};
    use crate::nbt::{Compound, Tag};

    fn edited(id: &str) -> io::Result<Item> {
        let mut stack = Item::new(id, 1)?;
        stack.set_custom_name(Some("Night watch"))?;
        stack.set_potion_scale(0.5);
        let bottle = Bottle {
            color: Some(0x125678),
            name: Some("watch".into()),
            effects: vec![Instance::visible(Effect::Speed, 181, 2)],
            ..Default::default()
        };
        stack.set_use_component(crate::brewing::CONTENTS, bottle.fields());
        Ok(stack)
    }

    #[test]
    fn ready_keeps_the_edited_hand_and_uses_its_consumable_ticks() -> io::Result<()> {
        let mut witch = Mob::new(1, Kind::Witch, Default::default(), false)?;
        for (seconds, ticks) in [(0.25_f32, 5), (16., 320), (0., 0)] {
            let mut stack = edited("potion")?;
            let mut usage = Compound::new();
            usage.insert("consume_seconds", Tag::Float(seconds.to_bits()));
            stack.set_use_component(custom::USE, usage);
            ready(&mut witch, stack.clone());
            for _ in 0..ticks {
                assert!(finish_drinking(&mut witch).is_none());
                assert_eq!(witch.carried_item(), Some(&stack));
            }
            assert!(witch.witch_drinking());
            assert_eq!(finish_drinking(&mut witch).as_deref(), Some(&stack));
            assert!(!witch.witch_drinking());
            assert!(witch.carried_item().is_none());
        }
        let mut stack = Item::new("potion", 1)?;
        ready(&mut witch, stack.clone());
        assert_eq!(witch.brain.witch.as_ref().unwrap().drinking, Some(32));
        stack.remove_use_component(custom::removal::NO_USE, false);
        ready(&mut witch, stack.clone());
        assert_eq!(finish_drinking(&mut witch).as_deref(), Some(&stack));
        Ok(())
    }

    #[test]
    fn consume_uses_custom_contents_and_the_original_duration_scale() -> io::Result<()> {
        let mut witch = Mob::new(2, Kind::Witch, Default::default(), false)?;
        let held = edited("potion")?;
        let mut replacement = Item::new("potion", 1)?;
        let empty = Bottle::from_item(&replacement).unwrap();
        assert_eq!(empty.raw_effects(None).unwrap().len(), 0);
        consume(&mut witch, &held, &replacement, None)?;
        assert!(witch.effects.is_empty());

        let mut bottle = Bottle::from_item(&held).unwrap();
        bottle.effects.push(Instance::visible(Effect::InstantHealth, 1, 0));
        bottle.effects.push(Instance::visible(Effect::Resistance, -1, 1));
        replacement.set_use_component(crate::brewing::CONTENTS, bottle.fields());
        replacement.set_potion_scale(2.);
        consume(&mut witch, &held, &replacement, None)?;
        let speed = witch.effects.get(Effect::Speed).unwrap().current();
        assert_eq!((speed.duration, speed.amplifier), (90, 2));
        assert_eq!(witch.effects.get(Effect::InstantHealth).unwrap().current().duration, 1);
        assert_eq!(witch.effects.get(Effect::Resistance).unwrap().current().duration, -1);
        Ok(())
    }

    #[test]
    fn throw_retains_custom_stack_through_impact_and_scales_the_dose() -> io::Result<()> {
        let witch = Mob::new(3, Kind::Witch, Default::default(), false)?;
        assert!(splash(None, None).is_none());
        assert!(splash(Some(edited("potion")?), None).is_none());
        let stack = edited("splash_potion")?;
        let shot = Thrown::witch_potion(
            4,
            &witch,
            splash(Some(stack.clone()), None).unwrap(),
            [1., 0., 0.],
            true,
            &mut crate::random::LegacyRandomSource::new(42),
        )?;
        assert!(shot.witch);
        assert_eq!(shot.item, stack);
        let bottle = Bottle::from_item(&shot.item).unwrap();
        assert_eq!(bottle.color, Some(0x125678));
        let mut target = ActiveEffects::default();
        target.apply(
            &bottle.raw_effects(None).unwrap(),
            Delivery::Splash(0.5, Bottle::duration_scale(&shot.item)),
        )?;
        let speed = target.get(Effect::Speed).unwrap().current();
        assert_eq!((speed.duration, speed.amplifier), (45, 2));
        Ok(())
    }
}
