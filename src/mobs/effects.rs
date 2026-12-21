//! LivingEntity.tickEffects advances active and hidden layers before AI.
use super::Mob;
use crate::effects::Event;

impl Mob {
    pub fn max_health(&self) -> f32 {
        self.attributes
            .max_health(self.base_health(), &self.effects)
    }

    pub fn tick_effects(&mut self, registry: &crate::registry::RegistrySnapshot) {
        if self.effects.is_empty() {
            return;
        }
        let events = self
            .effects
            .tick_living(self.ticks as u32, self.kind.undead());
        let max = self.max_health();
        self.health = self.health.min(max);
        self.attributes.cap_absorption(&mut self.effects);
        for event in events {
            if self.health <= 0. {
                break;
            }
            match event {
                Event::Regenerate if self.health < max => {
                    self.health = (self.health + 1.).min(max);
                }
                Event::Heal(amount) => {
                    self.health = (self.health + amount as f32).min(max);
                }
                Event::MagicDamage(amount) => {
                    self.hazard(registry, amount as f32, "minecraft:magic");
                }
                Event::Poison if self.health > 1. => {
                    self.hazard(registry, 1., "minecraft:magic");
                }
                Event::Wither => {
                    self.hazard(registry, 1., "minecraft:wither");
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brewing::Effect;
    use crate::mobs::Kind;

    fn apply(mob: &mut Mob, name: &str, duration: i32, amplifier: u8) {
        mob.effects
            .drink(&[Effect {
                effect: format!("minecraft:{name}"),
                duration,
                amplifier,
                ambient: false,
                visible: true,
                icon: true,
                instant: false,
            }])
            .unwrap();
    }

    fn tick(mob: &mut Mob, ticks: i32) {
        for _ in 0..ticks {
            mob.ticks += 1;
            mob.advance_damage();
            mob.tick_effects(&crate::registry::terrain_registry(&[]));
        }
    }

    #[test]
    fn poison_checks_remaining_duration_and_regeneration_stops_at_max() {
        let mut mob = Mob::new(1, Kind::Chicken, Default::default(), false).unwrap();
        mob.health = 2.;
        apply(&mut mob, "poison", 51, 0);
        tick(&mut mob, 1);
        assert_eq!(mob.health, 2.);
        tick(&mut mob, 1);
        assert_eq!(mob.health, 1.);
        assert_eq!(mob.damage_type, "minecraft:magic");
        tick(&mut mob, 49);
        assert!(mob.effects.is_empty());
        assert_eq!((mob.health, mob.damage_sequence), (1., 1));
        apply(&mut mob, "regeneration", 100, 1);
        tick(&mut mob, 100);
        assert_eq!(mob.health, mob.kind.max_health());
        assert!(mob.effects.is_empty());
    }

    #[test]
    fn fire_immunity_precedes_cooldown_and_resistance_precedes_absorption() {
        let mut mob = Mob::new(1, Kind::Cow, Default::default(), false).unwrap();
        apply(&mut mob, "fire_resistance", 40, 0);
        apply(&mut mob, "resistance", 40, 1);
        apply(&mut mob, "absorption", 40, 0);
        assert!(!mob.hazard(
            &crate::registry::terrain_registry(&[]),
            4.,
            "minecraft:lava"
        ));
        assert!(mob.hurt(&crate::registry::terrain_registry(&[]), 5., [0.; 2], None));
        assert_eq!(mob.effects.absorption(), 1.);
        assert_eq!(mob.health, mob.kind.max_health());
        tick(&mut mob, 40);
        assert!(mob.effects.is_empty());
        assert!(mob.hazard(
            &crate::registry::terrain_registry(&[]),
            4.,
            "minecraft:lava"
        ));
        assert_eq!(mob.health, mob.kind.max_health() - 4.);
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn final_protected_tick_precedes_drowning_and_fire_damage() -> std::io::Result<()> {
        let registry = crate::registry::RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let water = registry.default_block_state("minecraft:water").unwrap();
        let cell = |x, y, z| ([x, y, z] == [8, 64, 8]).then_some(water);
        let mut mob = Mob::new(1, Kind::Chicken, Default::default(), false)?;
        mob.pose.pos = [8.5, 64., 8.5];
        mob.air = -19;
        mob.fire_ticks = 20;
        apply(&mut mob, "water_breathing", 1, 0);
        apply(&mut mob, "fire_resistance", 1, 0);
        for air in [-15, -16] {
            let source = mob.clone();
            tick(&mut mob, 1);
            assert!(mob.effects.is_empty());
            mob.environment(&registry, None, &cell, &source, |_, _, _| unreachable!())?;
            assert_eq!(mob.air, air);
            assert_eq!(mob.health, mob.kind.max_health());
        }
        apply(&mut mob, "breath_of_the_nautilus", 20, 0);
        for (conduit, expected) in [(false, -16), (true, -12)] {
            if conduit {
                apply(&mut mob, "conduit_power", 20, 0);
            }
            let source = mob.clone();
            tick(&mut mob, 1);
            mob.environment(&registry, None, &cell, &source, |_, _, _| unreachable!())?;
            assert_eq!(mob.air, expected);
        }
        Ok(())
    }

    #[test]
    fn witch_resists_magic_but_wither_can_kill() {
        let mut mob = Mob::new(1, Kind::Witch, Default::default(), false).unwrap();
        mob.health = 2.;
        apply(&mut mob, "poison", 25, 0);
        tick(&mut mob, 25);
        assert_eq!(mob.health, 1.85);
        mob.health = 1.;
        apply(&mut mob, "wither", 40, 0);
        tick(&mut mob, 1);
        assert_eq!(mob.health, 0.);
        assert_eq!(mob.damage_type, "minecraft:wither");
    }
}
