//! LivingEntity sends explicit add/remove effect packets to passengers.
//! Ordinary observers see the synced particles, flags and attributes.
use super::*;
use crate::config::Visuals;
use crate::effects::Kind as Effect;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Appearance {
    pub flags: u8,
    // Track the visible kinds by ambient flag without copying durations or
    // hidden effect chains into each observer's baseline.
    particles: [u64; 2],
    ambient: bool,
}

impl Appearance {
    pub(super) const INITIAL: Self = Self {
        flags: 0,
        particles: [0; 2],
        ambient: false,
    };

    pub(super) fn of(mob: &Mob, visuals: &Visuals, previous: Self) -> Self {
        let effects = &mob.effects;
        let invisible = mob.invisible_tag || effects.get(Effect::Invisibility).is_some();
        let glowing = mob.glowing_tag || effects.get(Effect::Glowing).is_some();
        let hide = (visuals.hide_flames_on_entities_with_invisibility && invisible)
            || (visuals.hide_flames_on_entities_with_fire_resistance
                && effects.get(Effect::FireResistance).is_some());
        let flames = mob.fire_ticks > 0 && !hide && !matches!(mob.kind, Kind::MagmaCube(_));
        let mut particles = [0; 2];
        for effect in effects.iter() {
            let current = effect.current();
            if current.visible {
                particles[usize::from(current.ambient)] |= 1 << effect.kind as u8;
            }
        }
        // When the last effect expires, LivingEntity.removeEffectParticles
        // clears only the list. With active effects, only visible ones count.
        let ambient = if effects.is_empty() {
            previous.ambient
        } else {
            particles[0] == 0
        };
        Self {
            flags: u8::from(flames) | (u8::from(invisible) << 5) | (u8::from(glowing) << 6),
            particles,
            ambient,
        }
    }

    pub(super) fn append(
        self,
        body: &mut Vec<u8>,
        previous: Self,
        mob: &Mob,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        if self.particles != previous.particles {
            body.extend([10, 17]); // DATA_EFFECT_PARTICLES, PARTICLES
            let count = body.len();
            body.push(0); // fewer than 128 registered effects
            for effect in mob.effects.iter() {
                let current = effect.current();
                if current.visible {
                    transfer::particle(body, registry, effect.kind, current.ambient)?;
                    body[count] += 1;
                }
            }
        }
        if self.ambient != previous.ambient {
            body.extend([11, 8, u8::from(self.ambient)]);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Modifiers {
    living: crate::effects::LivingModifiers,
    health_boost: i32,
    covered: bool,
    armor: [Option<u8>; 4],
    body_defense: i32,
    tame: bool,
}

impl Modifiers {
    pub(super) fn of(mob: &Mob) -> Self {
        Self {
            living: crate::effects::LivingModifiers::for_mob(
                &mob.effects,
                mob.kind.speed() as f32,
                mob.brain.frost_speed,
                mob.brain.cold,
            )
            .attacking(mob.kind == Kind::Enderman && mob.brain.prey.is_some())
            .drinking(mob.witch_drinking())
            .zombie(
                if mob.kind == Kind::Piglin && mob.baby() {
                    Some(f64::from(0.2f32))
                } else {
                    mob.baby_zombie.then_some(mob.baby_speed)
                },
                mob.kind == Kind::ZombifiedPiglin && mob.brain.piglin.anger_end > 0,
            ),
            health_boost: mob.effects.level(Effect::HealthBoost),
            covered: mob.brain.covered,
            armor: mob.gear.tiers(),
            body_defense: if mob.wolf.armor.is_some() {
                11
            } else {
                mob.horse.defense().0
            },
            tame: mob.wolf.owner.is_some(),
        }
    }

    pub(super) fn packet(
        self,
        mob: &Mob,
        registry: &RegistrySnapshot,
        previous: Option<Self>,
    ) -> io::Result<Vec<u8>> {
        let mut body = wire::header(mob.id);
        let count = body.len();
        body.push(0);
        let base = |body: &mut Vec<u8>, name: &str, amount: f64| -> io::Result<()> {
            let key = registry
                .id("minecraft:attribute", name)
                .ok_or_else(|| invalid("missing mob attribute"))?;
            put_varint(body, key as usize);
            body.extend(amount.to_be_bytes());
            body.push(0);
            body[count] += 1;
            Ok(())
        };
        let pair = previous.is_none();
        let old = previous.unwrap_or_default();
        if pair || self.health_boost != old.health_boost || self.tame != old.tame {
            crate::effects::write_max_health(
                &mut body,
                registry,
                mob.base_health(),
                self.health_boost,
            )?;
            body[count] += 1;
        }
        // Luck is absent from LivingEntity.createLivingAttributes. Attack
        // damage (Strength, Weakness) is server-only.
        let mut changes = self.living.changes(old.living);
        if pair {
            changes[0] = Some(Effect::Speed);
            if mob.kind == Kind::HappyGhast {
                base(&mut body, "minecraft:flying_speed", 0.05)?;
                base(&mut body, "minecraft:camera_distance", 8.)?;
            } else if mob.kind == Kind::Ghast {
                base(&mut body, "minecraft:flying_speed", 0.06)?;
            } else if mob.kind == Kind::Bee {
                base(&mut body, "minecraft:flying_speed", f64::from(0.6f32))?;
            }
            if mob.kind.horse_family() {
                changes[1] = Some(Effect::JumpBoost); // safe fall distance
                let step = if mob.kind.camel() { 1.5 } else { 1. };
                base(&mut body, "minecraft:step_height", step)?;
                base(&mut body, "minecraft:fall_damage_multiplier", 0.5)?;
                base(&mut body, "minecraft:jump_strength", mob.horse.jump)?;
            }
        }
        for kind in changes.into_iter().flatten() {
            self.living.write_living(
                &mut body,
                kind,
                registry,
                mob.kind.horse_family().then_some(mob.horse.speed),
            )?;
            body[count] += 1;
        }
        if pair && mob.kind == Kind::Enderman {
            base(&mut body, "minecraft:step_height", 1.)?;
        }
        if self.covered != old.covered {
            base(&mut body, "minecraft:armor", 0.)?;
            if self.covered {
                *body.last_mut().unwrap() = 1;
                crate::protocol::put_string(&mut body, "minecraft:covered");
                body.extend(20f64.to_be_bytes());
                body.push(0); // ADD_VALUE
            }
        }
        if self.body_defense != old.body_defense {
            let points = self.body_defense;
            let toughness = mob.horse.defense().1;
            for (key, amount) in [
                ("minecraft:armor", f64::from(points)),
                ("minecraft:armor_toughness", f64::from(toughness)),
            ] {
                base(&mut body, key, 0.)?;
                if points > 0 {
                    *body.last_mut().unwrap() = 1;
                    crate::protocol::put_string(&mut body, "minecraft:armor.body");
                    body.extend(amount.to_be_bytes());
                    body.push(0);
                }
            }
        }
        let zombie = matches!(mob.kind, Kind::Zombie | Kind::Drowned | Kind::Husk);
        if self.armor != old.armor {
            mob.gear
                .stats()
                .write_with_base(&mut body, registry, if zombie { 2. } else { 0. })?;
            body[count] += 2;
        } else if pair && zombie {
            base(&mut body, "minecraft:armor", 2.)?;
        } else if pair && let Kind::MagmaCube(size) = mob.kind {
            base(&mut body, "minecraft:armor", f64::from(size) * 3.)?;
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(kind: Effect, visible: bool, ambient: bool) -> crate::brewing::Effect {
        crate::brewing::Effect {
            effect: kind.name().into(),
            duration: 80,
            amplifier: 0,
            ambient,
            visible,
            icon: true,
            instant: false,
        }
    }

    #[test]
    fn glowing_mob_keeps_outline_with_invisibility_and_hidden_particles() -> io::Result<()> {
        let mut mob = Mob::new(5, Kind::Cow, EntityPose::default(), false)?;
        mob.effects.drink(&[
            effect(Effect::Glowing, false, false),
            effect(Effect::Invisibility, false, false),
            effect(Effect::Darkness, true, false),
        ])?;
        let saved = mob.save();
        assert!(saved.get("Glowing").is_none());
        let mut restored = Mob::load(6, &saved)?;
        let visuals = Visuals::default();
        let state = Appearance::of(&restored, &visuals, Appearance::INITIAL);
        assert_eq!(state.flags, 32 | 64);
        assert_eq!(state.particles, [1u64 << Effect::Darkness as u8, 0]);
        restored.effects.remove(Effect::Glowing);
        assert_eq!(Appearance::of(&restored, &visuals, state).flags, 32);
        let mut permanent = saved;
        permanent.insert("Glowing", crate::nbt::Tag::Byte(1));
        let mut tagged = Mob::load(7, &permanent)?;
        assert_eq!(tagged.save(), permanent);
        tagged.effects.clear();
        assert_eq!(Appearance::of(&tagged, &visuals, state).flags, 64);
        permanent.insert("Glowing", crate::nbt::Tag::Byte(2));
        assert!(Mob::load(8, &permanent).is_err());
        Ok(())
    }

    #[test]
    fn mob_invisibility_and_canvas_flames_are_independent_of_particles() -> io::Result<()> {
        let mut mob = Mob::new(5, Kind::Cow, EntityPose::default(), false)?;
        mob.fire_ticks = 10;
        let visible = Visuals::default();
        let hidden = Visuals {
            hide_flames_on_entities_with_invisibility: true,
            hide_flames_on_entities_with_fire_resistance: true,
            ..Default::default()
        };
        mob.effects
            .drink(&[effect(Effect::Invisibility, false, false)])?;
        let state = Appearance::of(&mob, &visible, Appearance::INITIAL);
        assert_eq!(
            (state.flags, state.particles, state.ambient),
            (33, [0; 2], true)
        );
        assert_eq!(Appearance::of(&mob, &hidden, state).flags, 32);
        mob.effects.clear();
        let empty = Appearance::of(&mob, &hidden, state);
        assert_eq!((empty.flags, empty.ambient), (1, true));
        mob.effects
            .drink(&[effect(Effect::FireResistance, true, false)])?;
        let protected = Appearance::of(&mob, &hidden, empty);
        assert_eq!((protected.flags, protected.ambient), (0, false));
        assert_eq!(mob.fire_ticks, 10);
        Ok(())
    }

    #[test]
    #[ignore = "requires a vanilla registry snapshot"]
    fn mob_effect_fields_and_speed_modifiers_clear_on_expiry() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let mut mob = Mob::new(5, Kind::Cow, EntityPose::default(), false)?;
        mob.effects.drink(&[effect(Effect::Speed, true, true)])?;
        let visuals = Visuals::default();
        let initial = Appearance::INITIAL;
        let state = Appearance::of(&mob, &visuals, initial);
        let stats = Modifiers::of(&mob);
        let mut data = Vec::new();
        state.append(&mut data, initial, &mob, &registry)?;
        let mut expected = vec![10, 17, 1];
        let particle = registry
            .id("minecraft:particle_type", "minecraft:entity_effect")
            .unwrap();
        put_varint(&mut expected, particle as usize);
        expected.extend((3402751u32 | 38 << 24).to_be_bytes());
        expected.extend([11, 8, 1]);
        assert_eq!(data, expected);
        let changed = stats.packet(&mob, &registry, Some(Modifiers::default()))?;
        assert_eq!(
            changed,
            mob.effects
                .attribute_packet(Effect::Speed, 5, &registry, 0.2, false)?
                .unwrap()
        );
        assert!(
            stats
                .packet(&mob, &registry, None)?
                .ends_with(&changed[2..])
        );
        for tick in 1..80 {
            mob.effects.tick(tick);
            assert!(state == Appearance::of(&mob, &visuals, state));
        }
        mob.effects.tick(80);
        let next = Appearance::of(&mob, &visuals, state);
        data.clear();
        next.append(&mut data, state, &mob, &registry)?;
        assert_eq!(data, [10, 17, 0]);
        let removed = Modifiers::of(&mob).packet(&mob, &registry, Some(stats))?;
        assert_eq!(
            removed,
            mob.effects
                .attribute_packet(Effect::Speed, 5, &registry, 0.2, false)?
                .unwrap()
        );
        Ok(())
    }
    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn frozen_mob_sends_additive_speed_before_potion_multiplier() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let mut mob = Mob::new(5, Kind::Cow, EntityPose::default(), false)?;
        mob.effects.drink(&[effect(Effect::Speed, true, false)])?;
        let warm = Modifiers::of(&mob);
        mob.brain.frost_speed = -0.025;
        let cold = Modifiers::of(&mob);
        let mut expected = vec![5, 1];
        let id = registry
            .id("minecraft:attribute", "minecraft:movement_speed")
            .unwrap();
        put_varint(&mut expected, id as usize);
        expected.extend(Kind::Cow.speed().to_be_bytes());
        expected.push(2);
        for (name, value, operation) in [
            ("minecraft:powder_snow", -0.025f32, 0),
            ("minecraft:effect.speed", 0.2f32, 2),
        ] {
            crate::protocol::put_string(&mut expected, name);
            expected.extend(f64::from(value).to_be_bytes());
            expected.push(operation);
        }
        assert_eq!(cold.packet(&mob, &registry, Some(warm))?, expected);
        assert!(
            cold.packet(&mob, &registry, None)?
                .ends_with(&expected[2..])
        );
        mob.brain.frost_speed = 0.;
        assert_eq!(
            Modifiers::of(&mob).packet(&mob, &registry, Some(cold))?,
            mob.effects
                .attribute_packet(Effect::Speed, 5, &registry, 0.2, false)?
                .unwrap()
        );
        Ok(())
    }
}
