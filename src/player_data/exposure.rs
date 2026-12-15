//! Vanilla air supply and fire duration, with CraftBukkit's per-player
//! maximum air override. The wire air value is a signed VarInt, including
//! the negative interval before a drowning pulse.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exposure {
    pub air: i32,
    pub max_air: i32,
    pub fire: i32,
    pub frozen: i32,
    pub freeze_locked: bool,
}

impl Default for Exposure {
    fn default() -> Self {
        Self {
            air: 300,
            max_air: 300,
            fire: 0,
            frozen: 0,
            freeze_locked: false,
        }
    }
}

impl Exposure {
    /// Default oxygen bonus, without an air-change listener or effects.
    pub fn breathe(&mut self, submerged: bool) -> bool {
        self.breathe_with(submerged.then(|| self.air.wrapping_sub(1)))
    }

    /// LivingEntity.baseTick and MobEffectUtil.shouldEffectsRefillAirsupply.
    /// A bubble column counts as air. Elsewhere underwater, Nautilus alone
    /// holds the current supply even for entities that cannot drown.
    pub(crate) fn breathe_with_effects(
        &mut self,
        submerged: bool,
        vulnerable: bool,
        effects: &crate::effects::ActiveEffects,
        decrease: impl FnOnce(i32) -> i32,
    ) -> bool {
        use crate::effects::Kind;
        if submerged
            && effects.get(Kind::WaterBreathing).is_none()
            && effects.get(Kind::ConduitPower).is_none()
        {
            if effects.get(Kind::BreathOfTheNautilus).is_some() {
                return false;
            }
            if vulnerable {
                return self.breathe_with(Some(decrease(self.air)));
            }
        }
        self.breathe_with(None)
    }

    fn breathe_with(&mut self, underwater_air: Option<i32>) -> bool {
        if let Some(next) = underwater_air {
            self.air = next;
            if self.air <= -20 {
                self.air = 0;
                return true;
            }
        } else if self.air < self.max_air {
            self.air = (self.air + 4).min(self.max_air);
        }
        false
    }

    /// Tick the previous burn before applying new inside-block effects.
    pub fn burn(&mut self, wet: bool, lava: bool) -> bool {
        self.burn_with(wet, lava, 300)
    }

    pub(crate) fn burn_with(&mut self, wet: bool, lava: bool, duration: i32) -> bool {
        if wet && self.fire > 0 {
            self.fire = -20;
        }
        let damage = self.fire > 0 && self.fire % 20 == 0 && !lava;
        if self.fire > 0 {
            self.fire -= 1;
        }
        if lava && !wet {
            self.fire = self.fire.max(duration);
        }
        damage
    }

    /// Called after inside-block effects. Leather equipment prevents new
    /// freezing and lets a player thaw even while inside powder snow.
    pub fn freeze(&mut self, snow: bool, immune: bool, heat: bool, age: u32) -> bool {
        if !self.freeze_locked {
            self.frozen = if heat {
                0
            } else if snow && !immune {
                self.frozen.saturating_add(1).min(140)
            } else {
                (self.frozen - 2).max(0)
            };
        }
        !immune && self.frozen >= 140 && age.is_multiple_of(40)
    }

    pub(crate) fn respawn(&mut self) {
        self.frozen = 0;
        self.air = self.max_air;
        self.fire = 0;
    }

    fn check(self) -> io::Result<Self> {
        if !(0..=i16::MAX as i32).contains(&self.max_air)
            || self.frozen < 0
            || i16::try_from(self.air).is_err()
            || i16::try_from(self.fire).is_err()
        {
            return Err(invalid("unsupported persisted air or fire duration"));
        }
        Ok(self)
    }
}

impl PlayerData {
    pub fn exposure(&self) -> io::Result<Exposure> {
        let max_air = integer(&self.root, "Bukkit.MaxAirSupply", 300)?;
        Exposure {
            air: integer(&self.root, "Air", max_air)?,
            max_air,
            fire: integer(&self.root, "Fire", 0)?,
            frozen: integer(&self.root, "TicksFrozen", 0)?,
            freeze_locked: integer(&self.root, "Paper.FreezeLock", 0)? != 0,
        }
        .check()
    }
    pub fn set_exposure(&mut self, value: Exposure) -> io::Result<()> {
        value.check()?;
        self.root.insert("Air", Tag::Short(value.air as i16));
        self.root.insert("Fire", Tag::Short(value.fire as i16));
        if value.frozen == 0 {
            self.root.remove("TicksFrozen");
        } else {
            self.root.insert("TicksFrozen", Tag::Int(value.frozen));
        }
        if value.freeze_locked {
            self.root.insert("Paper.FreezeLock", Tag::Byte(1));
        } else {
            self.root.remove("Paper.FreezeLock");
        }
        if value.max_air == 300 {
            self.root.remove("Bukkit.MaxAirSupply");
        } else {
            self.root
                .insert("Bukkit.MaxAirSupply", Tag::Int(value.max_air));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn powder_snow_thaws_twice_as_fast_and_respects_equipment_and_paper_lock() {
        let mut e = Exposure::default();
        for age in 1..160 {
            assert!(!e.freeze(true, false, false, age));
        }
        assert_eq!(e.frozen, 140);
        assert!(e.freeze(true, false, false, 160));
        assert!(!e.freeze(true, true, false, 161));
        assert_eq!(e.frozen, 138);
        assert!(!e.freeze(false, false, false, 162));
        assert_eq!(e.frozen, 136);
        e.freeze_locked = true;
        e.freeze(true, false, true, 163);
        let mut data = PlayerData::new_creative("Frost", [5; 16], PlayerPose::default()).unwrap();
        data.set_exposure(e).unwrap();
        let mut e = data.exposure().unwrap();
        assert!(e.freeze_locked && e.frozen == 136);
        e.freeze_locked = false;
        e.freeze(false, false, true, 164);
        data.set_exposure(e).unwrap();
        assert_eq!(data.exposure().unwrap(), Exposure::default());
    }

    #[test]
    fn water_effects_preserve_or_refill_air_and_skip_respiration_rolls() {
        use crate::effects::{ActiveEffects, Kind};

        // The eight MobEffectUtil combinations: only mask 0 lacks
        // protection, and mask 1 alone suppresses underwater recovery.
        for mask in 0..8 {
            let mut effects = ActiveEffects::default();
            for (bit, kind) in [
                (1, Kind::BreathOfTheNautilus),
                (2, Kind::WaterBreathing),
                (4, Kind::ConduitPower),
            ] {
                if mask & bit != 0 {
                    effects
                        .drink(&[crate::brewing::Effect {
                            effect: kind.name().into(),
                            duration: 60,
                            amplifier: 0,
                            ambient: true,
                            visible: true,
                            icon: true,
                            instant: false,
                        }])
                        .unwrap();
                }
            }
            for submerged in [true, false] {
                for vulnerable in [true, false] {
                    let mut air = Exposure {
                        air: -19,
                        ..Default::default()
                    };
                    let drown = submerged && vulnerable && mask == 0;
                    let hit = air.breathe_with_effects(submerged, vulnerable, &effects, |n| {
                        assert!(drown);
                        n - 1
                    });
                    assert_eq!(hit, drown);
                    let expected = match (drown, submerged, mask) {
                        (true, _, _) => 0,
                        (_, true, 1) => -19,
                        _ => -15,
                    };
                    assert_eq!(air.air, expected);
                }
            }
        }
    }

    #[test]
    fn drowning_repeats_from_zero_and_refills_four_per_tick() {
        let mut e = Exposure::default();
        for _ in 0..319 {
            assert!(!e.breathe(true));
        }
        assert_eq!(e.air, -19);
        assert!(e.breathe(true));
        for _ in 0..19 {
            assert!(!e.breathe(true))
        }
        assert!(e.breathe(true));
        for _ in 0..76 {
            assert!(!e.breathe(false))
        }
        assert_eq!(e.air, 300);
    }

    #[test]
    fn lava_refreshes_burn_water_extinguishes_and_save_keeps_signed_shorts() {
        let mut e = Exposure {
            air: -4,
            max_air: 101,
            fire: 0,
            frozen: 0,
            freeze_locked: false,
        };
        for _ in 0..10 {
            assert!(!e.burn(false, true));
        }
        assert_eq!(e.fire, 300);
        assert!(e.burn(false, false));
        assert!(!e.burn(true, false));
        assert_eq!(e.fire, -20);
        let mut data = PlayerData::new_creative("Diver", [4; 16], PlayerPose::default()).unwrap();
        assert_eq!(data.exposure().unwrap(), Exposure::default());
        data.set_exposure(e).unwrap();
        let root = data.into_nbt();
        assert_eq!(root.get("Air"), Some(&Tag::Short(-4)));
        assert_eq!(root.get("Fire"), Some(&Tag::Short(-20)));
        let mut restored = PlayerData::from_nbt(root, [4; 16]).unwrap();
        assert_eq!(restored.exposure().unwrap(), e);
        e.max_air = -1;
        assert!(restored.set_exposure(e).is_err());
        assert_eq!(restored.exposure().unwrap().max_air, 101);
    }
}
