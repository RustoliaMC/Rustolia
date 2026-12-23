//! Default player health and the 26.3 FoodData clock. Regeneration spends
//! exhaustion on the tick it heals. The food deduction occurs on a later tick.
use super::*;
use crate::properties::Difficulty;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vitals {
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub timer: i32,
    pub fall_distance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum FoodChange {
    Level(i32),
    Exhaust(f32),
    Heal { amount: f64, fast: bool },
}

impl Default for Vitals {
    fn default() -> Self {
        Self {
            health: 20.,
            food: 20,
            saturation: 5.,
            exhaustion: 0.,
            timer: 0,
            fall_distance: 0.,
        }
    }
}

impl Vitals {
    fn check(self, data: &PlayerData) -> io::Result<Self> {
        let max = if self.health > 20. {
            data.attributes()?.max_health(20., &data.active_effects()?)
        } else {
            20.
        };
        if !(0.0..=max).contains(&self.health)
            || !self.saturation.is_finite()
            || !self.exhaustion.is_finite()
            || self.timer < 0
            || !self.fall_distance.is_finite()
        {
            return Err(invalid("unsupported player health or food state"));
        }
        Ok(self)
    }

    pub fn packet(&self) -> Vec<u8> {
        let mut body = self.health.to_be_bytes().to_vec();
        crate::protocol::put_varint(&mut body, self.food as u32 as usize);
        body.extend(self.saturation.to_be_bytes());
        body
    }

    pub fn exhaust(&mut self, amount: f32) {
        if amount.is_finite() {
            self.exhaustion = (self.exhaustion + amount).min(40.);
        }
    }

    pub fn eat(&mut self, nutrition: i32, saturation: f32) {
        self.food = self.food.saturating_add(nutrition).clamp(0, 20);
        self.saturation = (self.saturation + saturation).clamp(0., self.food as f32);
    }

    pub(crate) fn restore_peaceful_food(&mut self, age: u32) {
        if age.is_multiple_of(20) && self.saturation < 20. {
            self.saturation += 1.;
        }
        if age.is_multiple_of(10) && self.food < 20 {
            self.food += 1;
        }
    }

    /// Returns true only when the starvation branch damages this player.
    pub fn tick(&mut self, difficulty: Difficulty, natural_regen: bool) -> bool {
        if self.tick_food(difficulty, natural_regen, 20.) {
            self.health = (self.health - 1.).max(0.);
            return true;
        }
        false
    }

    /// Report a starvation attempt, leaving damage cooldown to the player.
    pub(crate) fn tick_food(
        &mut self,
        difficulty: Difficulty,
        natural_regen: bool,
        max_health: f32,
    ) -> bool {
        self.tick_food_with(difficulty, natural_regen, max_health, |_, event| {
            Ok(Some(event))
        })
        .expect("infallible vanilla food tick")
    }

    pub(crate) fn tick_food_with(
        &mut self,
        difficulty: Difficulty,
        natural_regen: bool,
        max_health: f32,
        notify: impl FnMut(Self, FoodChange) -> io::Result<Option<FoodChange>>,
    ) -> io::Result<bool> {
        self.tick_food_at(
            difficulty,
            natural_regen,
            max_health,
            Self::DEFAULT_RATES,
            notify,
        )
    }

    pub(crate) const DEFAULT_RATES: [i32; 3] = [10, 80, 80];

    pub(crate) fn tick_food_at(
        &mut self,
        difficulty: Difficulty,
        natural_regen: bool,
        max_health: f32,
        [fast, slow, starvation]: [i32; 3],
        mut notify: impl FnMut(Self, FoodChange) -> io::Result<Option<FoodChange>>,
    ) -> io::Result<bool> {
        if self.health <= 0. {
            return Ok(false);
        }
        if self.exhaustion > 4. {
            self.exhaustion -= 4.;
            if self.saturation > 0. {
                self.saturation = (self.saturation - 1.).max(0.);
            } else if difficulty != Difficulty::Peaceful {
                let next = FoodChange::Level(self.food.wrapping_sub(1).max(0));
                if let Some(FoodChange::Level(level)) = notify(*self, next)? {
                    self.food = level;
                }
            }
        }
        if natural_regen && self.health < max_health && self.food >= 18 {
            let saturated = self.saturation > 0. && self.food >= 20;
            self.timer = self.timer.wrapping_add(1);
            if self.timer >= if saturated { fast } else { slow } {
                let spent = if saturated {
                    self.saturation.min(6.)
                } else {
                    6.
                };
                let heal = FoodChange::Heal {
                    amount: f64::from(spent / 6.),
                    fast: saturated,
                };
                if let Some(FoodChange::Heal { amount, .. }) = notify(*self, heal)?
                    && amount.is_finite()
                    && amount >= 0.
                {
                    self.health =
                        (f64::from(self.health) + amount).min(f64::from(max_health)) as f32;
                }
                // FoodData dispatches exhaustion even when healing is vetoed.
                if let Some(FoodChange::Exhaust(amount)) =
                    notify(*self, FoodChange::Exhaust(spent))?
                {
                    self.exhaust(amount);
                }
                self.timer = 0;
            }
        } else if self.food <= 0 {
            self.timer = self.timer.wrapping_add(1);
            if self.timer >= starvation {
                self.timer = 0;
                if self.health > 10.
                    || difficulty == Difficulty::Hard
                    || self.health > 1. && difficulty == Difficulty::Normal
                {
                    return Ok(true);
                }
            }
        } else {
            self.timer = 0;
        }
        Ok(false)
    }

    /// LivingEntity uses the floor of fall power with a small positive
    /// epsilon. The movement delta is narrowed to a Java float before use.
    pub fn fall(&mut self, dy: f64, landing: bool, modifier: f32) -> i32 {
        let damage = self.landing_damage(dy, landing, modifier);
        self.health = (self.health - damage as f32).max(0.);
        damage
    }

    pub(crate) fn landing_damage(&mut self, dy: f64, landing: bool, modifier: f32) -> i32 {
        if dy < 0. {
            self.fall_distance -= f64::from(dy as f32);
        }
        if !landing {
            return 0;
        }
        let distance = std::mem::take(&mut self.fall_distance);
        Self::fall_damage(distance, 3., modifier, 1.)
    }

    pub(crate) fn fall_damage(distance: f64, safe: f64, modifier: f32, multiplier: f64) -> i32 {
        ((distance + 1.0e-6 - safe) * f64::from(modifier) * multiplier)
            .floor()
            .max(0.) as i32
    }
}

impl PlayerData {
    pub(crate) fn permanently_invulnerable(&self) -> bool {
        match self.root.get("Invulnerable") {
            Some(Tag::Byte(value)) => *value != 0,
            Some(Tag::Short(value)) => *value as i8 != 0,
            Some(Tag::Int(value)) => *value as i8 != 0,
            Some(Tag::Long(value)) => *value as i8 != 0,
            Some(Tag::Float(value)) => f32::from_bits(*value).floor() as i32 as i8 != 0,
            Some(Tag::Double(value)) => f64::from_bits(*value).floor() as i32 as i8 != 0,
            _ => false,
        }
    }

    pub(crate) fn set_permanently_invulnerable(&mut self, value: bool) {
        self.root.insert("Invulnerable", Tag::Byte(i8::from(value)));
    }

    pub(crate) fn attributes(&self) -> io::Result<crate::attributes::Attributes> {
        crate::attributes::Attributes::load(&self.root, true)
    }

    pub(crate) fn set_attributes(&mut self, values: &crate::attributes::Attributes) {
        values.save(&mut self.root);
    }

    // ServerPlayer reads a numeric byte through TagValueInput.getBooleanOr.
    // Older profiles have no pending burst.
    pub(crate) fn smash_particles(&self) -> bool {
        let byte = match self.root.get("spawn_extra_particles_on_fall") {
            Some(&Tag::Byte(n)) => n,
            Some(&Tag::Short(n)) => n as i8,
            Some(&Tag::Int(n)) => n as i8,
            Some(&Tag::Long(n)) => n as i8,
            Some(&Tag::Float(n)) => f32::from_bits(n).floor() as i32 as i8,
            Some(&Tag::Double(n)) => f64::from_bits(n).floor() as i32 as i8,
            _ => 0,
        };
        byte != 0
    }

    pub(crate) fn set_smash_particles(&mut self, pending: bool) {
        self.root
            .insert("spawn_extra_particles_on_fall", Tag::Byte(pending.into()));
    }

    pub(crate) fn entered_nether(&self) -> Option<[f64; 3]> {
        let Tag::List(items) = self.root.get("entered_nether_pos")? else {
            return None;
        };
        let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = items.as_slice() else {
            return None;
        };
        let pos = [*x, *y, *z].map(f64::from_bits);
        pos.into_iter().all(f64::is_finite).then_some(pos)
    }

    pub(crate) fn set_entered_nether(&mut self, pos: Option<[f64; 3]>) {
        if let Some(pos) = pos {
            self.root.insert("entered_nether_pos", vector(pos));
        } else {
            self.root.remove("entered_nether_pos");
        }
    }

    // LivingEntity persists a Vec3 independently from its countdown. A
    // point with zero time left is still meaningful during a long descent.
    pub(crate) fn impulse(&self) -> io::Result<(Option<[f64; 3]>, i32)> {
        let ticks = integer(&self.root, "current_impulse_context_reset_grace_time", 0)?;
        if ticks < 0 {
            return Err(invalid("negative impulse grace time"));
        }
        let point = match self.root.get("current_explosion_impact_pos") {
            None => None,
            Some(Tag::List(items)) => {
                let [Tag::Double(x), Tag::Double(y), Tag::Double(z)] = items.as_slice() else {
                    return Err(invalid("expected three doubles in impulse position"));
                };
                let pos = [*x, *y, *z].map(f64::from_bits);
                if !pos.into_iter().all(f64::is_finite) {
                    return Err(invalid("non-finite impulse position"));
                }
                Some(pos)
            }
            _ => return Err(invalid("invalid impulse position")),
        };
        Ok((point, ticks))
    }

    pub(crate) fn set_impulse(&mut self, point: Option<[f64; 3]>, ticks: i32) {
        self.root
            .insert("current_impulse_context_reset_grace_time", Tag::Int(ticks));
        if let Some(pos) = point {
            self.root
                .insert("current_explosion_impact_pos", vector(pos));
        } else {
            self.root.remove("current_explosion_impact_pos");
        }
    }

    pub fn vitals(&self) -> io::Result<Vitals> {
        let get = |key: &str, default: f32| match self.root.get(key) {
            None => Ok(default),
            Some(&Tag::Float(n)) => Ok(f32::from_bits(n)),
            _ => Err(invalid(format!("invalid player field {key}"))),
        };
        Vitals {
            health: get("Health", 20.)?,
            food: integer(&self.root, "foodLevel", 20)?,
            saturation: get("foodSaturationLevel", 5.)?,
            exhaustion: get("foodExhaustionLevel", 0.)?,
            timer: integer(&self.root, "foodTickTimer", 0)?,
            fall_distance: match self.root.get("fall_distance") {
                None => 0.,
                Some(&Tag::Double(n)) => f64::from_bits(n),
                Some(&Tag::Float(n)) => f64::from(f32::from_bits(n)),
                _ => return Err(invalid("invalid fall distance")),
            },
        }
        .check(self)
    }

    pub fn set_vitals(&mut self, state: Vitals) -> io::Result<()> {
        state.check(self)?;
        // ServerPlayer.reset clears the death animation counter. A checkpoint
        // on the death screen must preserve it until the first living save.
        if state.health > 0.
            && let Some(&Tag::Float(previous)) = self.root.get("Health")
            && f32::from_bits(previous) <= 0.
            && let Some(time) = self.root.get_mut("DeathTime")
        {
            *time = Tag::Short(0);
        }
        for (key, value) in [
            ("Health", Tag::Float(state.health.to_bits())),
            ("foodLevel", Tag::Int(state.food)),
            (
                "foodSaturationLevel",
                Tag::Float(state.saturation.to_bits()),
            ),
            (
                "foodExhaustionLevel",
                Tag::Float(state.exhaustion.to_bits()),
            ),
            ("foodTickTimer", Tag::Int(state.timer)),
            ("fall_distance", Tag::Double(state.fall_distance.to_bits())),
        ] {
            self.root.insert(key, value);
        }
        Ok(())
    }

    pub fn last_death(&self) -> io::Result<Option<(String, [i32; 3])>> {
        let Some(pos) = child(&self.root, "LastDeathLocation")? else {
            return Ok(None);
        };
        let dimension =
            string(pos, "dimension")?.ok_or_else(|| invalid("missing death dimension"))?;
        let Some(Tag::IntArray(values)) = pos.get("pos") else {
            return Err(invalid("invalid death position"));
        };
        Ok(Some((
            dimension,
            values
                .as_slice()
                .try_into()
                .map_err(|_| invalid("invalid death coordinates"))?,
        )))
    }

    fn attacker_uuid(&self, key: &str) -> io::Result<Option<[u8; 16]>> {
        let Some(tag) = self.root.get(key) else {
            return Ok(None);
        };
        let Tag::IntArray(parts) = tag else {
            return Err(invalid("invalid last hurt entity reference"));
        };
        if parts.len() != 4 {
            return Err(invalid("invalid last hurt entity UUID"));
        }
        let mut uuid = [0; 16];
        for (out, part) in uuid.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
            *out = part.to_be_bytes();
        }
        Ok(Some(uuid))
    }

    pub(crate) fn last_hurt_by_mob(&self) -> io::Result<Option<([u8; 16], i32)>> {
        let Some(uuid) = self.attacker_uuid("last_hurt_by_mob")? else {
            return Ok(None);
        };
        let elapsed = integer(&self.root, "ticks_since_last_hurt_by_mob", 0)?.max(0);
        Ok((elapsed <= 100).then_some((uuid, 100 - elapsed)))
    }

    pub(crate) fn set_last_hurt_by_mob(&mut self, credit: Option<([u8; 16], i32)>) {
        if let Some((uuid, remaining)) = credit {
            self.root.insert("last_hurt_by_mob", uuid_tag(uuid));
            self.root
                .insert("ticks_since_last_hurt_by_mob", Tag::Int(100 - remaining));
        } else {
            self.root.remove("last_hurt_by_mob");
            self.root.remove("ticks_since_last_hurt_by_mob");
        }
    }

    pub(crate) fn last_hurt_by_player(&self) -> io::Result<Option<([u8; 16], i32)>> {
        let Some(uuid) = self.attacker_uuid("last_hurt_by_player")? else {
            return Ok(None);
        };
        Ok(Some((
            uuid,
            integer(&self.root, "last_hurt_by_player_memory_time", 0)?,
        )))
    }

    pub(crate) fn set_last_hurt_by_player(
        &mut self,
        credit: Option<([u8; 16], i32)>,
    ) -> io::Result<()> {
        if self.last_hurt_by_player()? != credit {
            if let Some((uuid, ticks)) = credit {
                self.root.insert("last_hurt_by_player", uuid_tag(uuid));
                self.root
                    .insert("last_hurt_by_player_memory_time", Tag::Int(ticks));
            } else {
                self.root.remove("last_hurt_by_player");
                self.root.remove("last_hurt_by_player_memory_time");
            }
        }
        Ok(())
    }

    pub fn set_last_death(&mut self, dimension: &str, pos: [i32; 3]) -> io::Result<()> {
        child(&self.root, "LastDeathLocation")?;
        let data = child_mut(&mut self.root, "LastDeathLocation");
        data.insert("dimension", Tag::String(dimension.into()));
        data.insert("pos", Tag::IntArray(pos.to_vec()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_regeneration_exhaustion_survives_save_and_keeps_the_upper_bound() -> io::Result<()> {
        let mut state = Vitals {
            health: 16.,
            timer: 9,
            exhaustion: 1.,
            ..Default::default()
        };
        state.tick_food_with(Difficulty::Normal, true, 20., |_, event| {
            Ok(Some(match event {
                FoodChange::Exhaust(_) => FoodChange::Exhaust(-3.5),
                other => other,
            }))
        })?;
        assert_eq!(state.exhaustion, -2.5);
        let mut data = PlayerData::new_creative(
            "Food",
            [1; 16],
            PlayerPose {
                pos: [0., 64., 0.],
                rotation: [0.; 2],
                grounded: true,
            },
        )?;
        data.set_vitals(state)?;
        let mut restored = PlayerData::from_nbt(data.into_nbt(), [1; 16])?.vitals()?;
        assert_eq!(restored, state);
        restored.exhaust(f32::NEG_INFINITY);
        assert_eq!(restored.exhaustion, -2.5);
        restored.exhaust(50.);
        assert_eq!(restored.exhaustion, 40.);
        Ok(())
    }

    #[test]
    fn cooldown_and_exhaustion_thresholds_match_food_data() {
        let mut state = Vitals {
            health: 12.,
            exhaustion: 4.,
            ..Default::default()
        };
        for _ in 0..9 {
            assert!(!state.tick(Difficulty::Normal, true))
        }
        assert_eq!(state.saturation, 5.);
        assert_eq!(state.health, 12.);
        state.tick(Difficulty::Normal, true);
        assert_eq!(state.health, 12. + 5. / 6.);
        assert_eq!(state.exhaustion, 9.);
        state.tick(Difficulty::Normal, true);
        assert_eq!((state.saturation, state.exhaustion), (4., 5.));
        state.tick(Difficulty::Normal, true);
        assert_eq!((state.saturation, state.exhaustion), (3., 1.));
    }

    #[test]
    fn food_events_observe_previous_values_and_control_the_same_ticks_regeneration() {
        let mut state = Vitals {
            health: 12.,
            food: 18,
            saturation: 0.,
            exhaustion: 5.,
            timer: 79,
            ..Default::default()
        };
        let mut events = Vec::new();
        let starved = state
            .tick_food_with(Difficulty::Normal, true, 20., |previous, event| {
                events.push(event);
                assert_eq!(previous.food, 18);
                assert_eq!(previous.exhaustion, 1.);
                Ok(match event {
                    FoodChange::Level(17) => None,
                    FoodChange::Heal { fast: false, .. } => Some(FoodChange::Heal {
                        amount: 2.5,
                        fast: false,
                    }),
                    FoodChange::Exhaust(6.) => {
                        assert_eq!(previous.health, 14.5);
                        Some(event)
                    }
                    _ => panic!("unexpected food event"),
                })
            })
            .unwrap();
        assert!(!starved);
        assert_eq!(events.len(), 3);
        assert_eq!((state.health, state.food, state.exhaustion), (14.5, 18, 7.));
        state.timer = 79;
        state
            .tick_food_with(Difficulty::Normal, true, 20., |_, event| {
                assert_eq!(event, FoodChange::Level(17));
                Ok(Some(FoodChange::Level(12)))
            })
            .unwrap();
        assert_eq!((state.food, state.timer, state.exhaustion), (12, 0, 3.));
    }

    #[test]
    fn cancelled_or_invalid_heals_still_spend_exhaustion_and_reset_the_clock() {
        for amount in [None, Some(-1.), Some(f64::INFINITY), Some(f64::NAN)] {
            let mut state = Vitals {
                health: 16.,
                timer: 9,
                ..Default::default()
            };
            state
                .tick_food_with(Difficulty::Normal, true, 20., |_, event| {
                    if event == FoodChange::Exhaust(5.) {
                        return Ok(Some(event));
                    }
                    assert!(matches!(event, FoodChange::Heal { fast: true, .. }));
                    Ok(amount.map(|amount| FoodChange::Heal { amount, fast: true }))
                })
                .unwrap();
            assert_eq!((state.health, state.timer, state.exhaustion), (16., 0, 5.));
        }
    }

    #[test]
    fn starvation_and_landing() {
        for (difficulty, expected) in [
            (Difficulty::Easy, 10.),
            (Difficulty::Normal, 1.),
            (Difficulty::Hard, 0.),
        ] {
            let mut v = Vitals {
                food: 0,
                saturation: 0.,
                ..Default::default()
            };
            for _ in 0..2000 {
                v.tick(difficulty, true);
            }
            assert_eq!(v.health, expected);
        }
        let mut v = Vitals::default();
        assert_eq!(v.fall(-2., false, 1.), 0);
        assert_eq!(v.fall(-1.9999999, true, 1.), 1);
        assert_eq!(v.fall(-3.9, true, 1.), 0);
        assert_eq!(v.fall(-10., true, 0.2), 1);
        assert_eq!(v.health, 18.);
    }

    #[test]
    fn smash_particles_survive_a_reconnect_until_consumed() {
        let key = "spawn_extra_particles_on_fall";
        let mut data = PlayerData::new_creative("Alex", [1; 16], PlayerPose::default()).unwrap();
        assert!(!data.smash_particles());
        for value in [true, false] {
            data.set_smash_particles(value);
            assert_eq!(data.root.get(key), Some(&Tag::Byte(value.into())));
            data = PlayerData::from_nbt(data.into_nbt(), [1; 16]).unwrap();
            assert_eq!(data.smash_particles(), value);
        }
        data.root.insert(key, Tag::Int(256));
        assert!(!data.smash_particles());
        data.root.insert(key, Tag::Double((-0.5f64).to_bits()));
        assert!(data.smash_particles());
    }

    #[test]
    fn plugin_food_values_survive_a_profile_round_trip() -> io::Result<()> {
        let mut data = PlayerData::new_creative(
            "Food",
            [1; 16],
            PlayerPose {
                pos: [0., 64., 0.],
                rotation: [0.; 2],
                grounded: true,
            },
        )?;
        for food in [-1, 5, 21] {
            let state = Vitals {
                food,
                saturation: 30.,
                exhaustion: 50.,
                ..Default::default()
            };
            data.set_vitals(state)?;
            data = PlayerData::from_nbt(data.into_nbt(), [1; 16])?;
            assert_eq!(data.vitals()?, state);
        }
        Ok(())
    }

    #[test]
    fn save_round_trip_rejects_bad_values_without_partial_writes() {
        let mut data = PlayerData::new_creative(
            "Food",
            [1; 16],
            PlayerPose {
                pos: [0., 64., 0.],
                rotation: [0.; 2],
                grounded: true,
            },
        )
        .unwrap();
        assert_eq!(data.vitals().unwrap(), Vitals::default());
        let state = Vitals {
            food: 11,
            saturation: 1.5,
            exhaustion: 2.3,
            timer: 4,
            health: 11.,
            fall_distance: 2.5,
        };
        data.set_vitals(state).unwrap();
        data.set_last_death("minecraft:overworld", [-10, 0, 123])
            .unwrap();
        assert!(
            data.set_vitals(Vitals {
                health: f32::NAN,
                ..state
            })
            .is_err()
        );
        let loaded = PlayerData::from_nbt(data.into_nbt(), [1; 16]).unwrap();
        assert_eq!(loaded.vitals().unwrap(), state);
        assert_eq!(
            loaded.last_death().unwrap(),
            Some(("minecraft:overworld".into(), [-10, 0, 123]))
        );
    }
}
