//! Living entity damage mitigation, mace smashes, and combat history.

#[must_use]
pub fn damage_after_armor_absorb(damage: f32, armor: f32, toughness: f32) -> f32 {
    let divisor = 2.0 + toughness / 4.0;
    let effective_armor = (armor - damage / divisor).clamp(armor * 0.2, 20.0);
    damage * (1.0 - effective_armor / 25.0)
}

/// Applies Resistance and then enchantment protection. Bypassing effects skips
/// both stages, while bypassing magic skips enchantments. For a damage type
/// that bypasses only Resistance, supply no amplifier.
#[must_use]
pub fn damage_after_magic_absorb(
    damage: f32,
    resistance_amplifier: Option<u8>,
    epf: f32,
    bypasses_magic: bool,
    bypasses_effects: bool,
) -> f32 {
    if bypasses_effects {
        return damage;
    }
    let damage = resistance_amplifier.map_or(damage, |amplifier| {
        let prevented = (5 * (u16::from(amplifier) + 1)).min(25);
        if prevented == 25 {
            0.0
        } else {
            damage * f32::from(25 - prevented) / 25.0
        }
    });
    if damage <= 0.0 {
        0.0
    } else if bypasses_magic {
        damage
    } else {
        damage * (1.0 - epf.clamp(0.0, 20.0) / 25.0)
    }
}

#[must_use]
pub fn knockback_after_resistance(strength: f64, resistance: f64) -> f64 {
    strength * (1.0 - resistance.clamp(0.0, 1.0))
}

#[must_use]
pub fn can_mace_smash(fall_distance: f32, is_fall_flying: bool) -> bool {
    fall_distance > 1.5 && !is_fall_flying
}

#[must_use]
pub fn mace_smash_bonus_damage(fall_distance: f32) -> f32 {
    if fall_distance <= 3.0 {
        4.0 * fall_distance
    } else if fall_distance <= 8.0 {
        12.0 + 2.0 * (fall_distance - 3.0)
    } else {
        22.0 + (fall_distance - 8.0)
    }
}

/// Radial power for a normal smash, before the heavy-smash multiplier and
/// the target's knockback resistance.
#[must_use]
pub fn mace_smash_knockback_power(distance_sq: f64, radius: f64) -> f64 {
    (radius - distance_sq.sqrt()).max(0.0) * f64::from(0.7_f32)
}

const DAMAGE_TIMEOUT: i64 = 100;
const COMBAT_TIMEOUT: i64 = 300;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DeathMessageType {
    #[default]
    Default,
    FallVariants,
    IntentionalGameDesign,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FallLocation {
    Generic,
    Ladder,
    Vines,
    WeepingVines,
    TwistingVines,
    Scaffolding,
    OtherClimbable,
    Water,
}

impl FallLocation {
    fn death_message_key(self) -> &'static str {
        match self {
            Self::Generic => "death.fell.accident.generic",
            Self::Ladder => "death.fell.accident.ladder",
            Self::Vines => "death.fell.accident.vines",
            Self::WeepingVines => "death.fell.accident.weeping_vines",
            Self::TwistingVines => "death.fell.accident.twisting_vines",
            Self::Scaffolding => "death.fell.accident.scaffolding",
            Self::OtherClimbable => "death.fell.accident.other_climbable",
            Self::Water => "death.fell.accident.water",
        }
    }
}

/// A snapshot of an accepted hit. The attacker is the causing entity when
/// present, otherwise the direct source.
#[derive(Clone, Debug, Default)]
pub struct CombatEntry {
    /// The damage type's message ID, such as `player` or `badRespawnPoint`.
    pub message_id: String,
    pub death_message_type: DeathMessageType,
    pub damage: f32,
    pub fall_location: Option<FallLocation>,
    pub fall_distance: f64,
    pub is_fall: bool,
    pub always_most_significant_fall: bool,
    pub timestamp: i64,
    pub source_id: Option<i32>,
    pub attacker_id: Option<i32>,
    pub attacker_name: Option<String>,
    pub attacker_item_name: Option<String>,
    pub attacker_is_living: bool,
    pub attacker_is_player: bool,
}

impl CombatEntry {
    fn is_fall_damage(&self) -> bool {
        self.is_fall || self.always_most_significant_fall
    }

    fn fall_message_key(&self) -> &'static str {
        self.fall_location
            .unwrap_or(FallLocation::Generic)
            .death_message_key()
    }
}

#[derive(Debug, Default)]
pub struct CombatTracker {
    entries: Vec<CombatEntry>,
    combat_start: i64,
    combat_end: i64,
    in_combat: bool,
}

impl CombatTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_damage(&mut self, entry: CombatEntry, is_alive: bool) {
        self.recheck_status(entry.timestamp, is_alive);
        if !self.in_combat && is_alive && entry.attacker_is_living {
            self.in_combat = true;
            self.combat_start = entry.timestamp;
            self.combat_end = entry.timestamp;
        }
        self.entries.push(entry);
    }

    pub fn recheck_status(&mut self, current_tick: i64, is_alive: bool) {
        let timeout = if self.in_combat {
            COMBAT_TIMEOUT
        } else {
            DAMAGE_TIMEOUT
        };
        if self.entries.last().is_some_and(|entry| {
            !is_alive || current_tick.saturating_sub(entry.timestamp) > timeout
        }) {
            self.entries.clear();
            self.in_combat = false;
            self.combat_end = current_tick;
        }
    }

    #[must_use]
    pub fn combat_duration(&self, current_tick: i64) -> i64 {
        let end = if self.in_combat {
            current_tick
        } else {
            self.combat_end
        };
        end.saturating_sub(self.combat_start)
    }

    #[must_use]
    pub fn is_in_combat(&self) -> bool {
        self.in_combat
    }

    #[must_use]
    pub fn entries(&self) -> &[CombatEntry] {
        &self.entries
    }

    /// Returns the most recent attacker, even if environmental damage followed.
    #[must_use]
    pub fn last_attacker(&self) -> Option<i32> {
        self.entries
            .iter()
            .rev()
            .find_map(|entry| entry.attacker_id)
    }

    /// Selects the strongest living hit, giving a player credit if their
    /// strongest hit reached at least a third of that damage.
    #[must_use]
    pub fn killer_entry(&self) -> Option<&CombatEntry> {
        let mut living: Option<&CombatEntry> = None;
        let mut player: Option<&CombatEntry> = None;
        for entry in &self.entries {
            if entry.attacker_is_living && living.is_none_or(|best| entry.damage > best.damage) {
                living = Some(entry);
            }
            if entry.attacker_is_player && player.is_none_or(|best| entry.damage > best.damage) {
                player = Some(entry);
            }
        }
        player
            .filter(|entry| entry.damage >= living.map_or(0.0, |best| best.damage / 3.0))
            .or(living)
    }

    /// Selects the translation key. For a fatal hit without an attacker,
    /// external or tracked kill credit can select the `.player` variant.
    #[must_use]
    pub fn death_message_key(&self, kill_credit_name: Option<&str>) -> String {
        let Some(fatal) = self.entries.last() else {
            return "death.attack.generic".into();
        };
        match fatal.death_message_type {
            DeathMessageType::Default => {
                let suffix = if fatal.attacker_name.is_some() {
                    if fatal.attacker_item_name.is_some() {
                        ".item"
                    } else {
                        ""
                    }
                } else if kill_credit_name.is_some()
                    || self
                        .killer_entry()
                        .is_some_and(|entry| entry.attacker_name.is_some())
                {
                    ".player"
                } else {
                    ""
                };
                format!("death.attack.{}{suffix}", fatal.message_id)
            }
            DeathMessageType::FallVariants => self.fall_death_message_key(fatal).into(),
            DeathMessageType::IntentionalGameDesign => {
                format!("death.attack.{}.message", fatal.message_id)
            }
        }
    }

    fn most_significant_fall(&self) -> Option<&CombatEntry> {
        let mut largest_fall = 5.0;
        let mut largest_hit = 5.0;
        let mut fall = None;
        let mut alternative = None;
        for (index, entry) in self.entries.iter().enumerate() {
            let distance = if entry.always_most_significant_fall {
                f64::MAX
            } else {
                entry.fall_distance
            };
            if entry.is_fall_damage() && distance > largest_fall {
                largest_fall = distance;
                fall = self.entries.get(index.saturating_sub(1));
            }
            if entry.fall_location.is_some() && entry.damage > largest_hit {
                largest_hit = entry.damage;
                alternative = Some(entry);
            }
        }
        fall.or(alternative)
    }

    fn fall_death_message_key(&self, fatal: &CombatEntry) -> &'static str {
        let Some(precursor) = self.most_significant_fall() else {
            return fatal.fall_message_key();
        };
        if precursor.is_fall_damage() {
            return precursor.fall_message_key();
        }
        if precursor.attacker_name.is_some() && precursor.attacker_name != fatal.attacker_name {
            if precursor.attacker_item_name.is_some() {
                "death.fell.assist.item"
            } else {
                "death.fell.assist"
            }
        } else if fatal.attacker_name.is_some() {
            if fatal.attacker_item_name.is_some() {
                "death.fell.finish.item"
            } else {
                "death.fell.finish"
            }
        } else {
            "death.fell.killer"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
    }

    #[test]
    fn armor_curves_and_effective_armor_limits() {
        close(damage_after_armor_absorb(10.0, 20.0, 8.0), 3.0);
        close(damage_after_armor_absorb(10.0, 20.0, 12.0), 2.8);
        close(damage_after_armor_absorb(10.0, 7.0, 0.0), 9.2);
        close(damage_after_armor_absorb(100.0, 20.0, 8.0), 84.0);
        close(damage_after_armor_absorb(10.0, 30.0, 12.0), 2.0);
        close(damage_after_armor_absorb(10.0, 0.0, 0.0), 10.0);
    }

    #[test]
    fn resistance_and_epf_stack_with_caps() {
        close(
            damage_after_magic_absorb(25.0, Some(0), 5.0, false, false),
            16.0,
        );
        close(
            damage_after_magic_absorb(25.0, Some(1), 99.0, false, false),
            3.0,
        );
        close(
            damage_after_magic_absorb(25.0, None, -10.0, false, false),
            25.0,
        );
        for amplifier in [4, u8::MAX] {
            assert_eq!(
                damage_after_magic_absorb(25.0, Some(amplifier), 10.0, false, false),
                0.0
            );
        }
    }

    #[test]
    fn magic_bypass_skips_epf_and_effects_bypass_skips_both() {
        close(
            damage_after_magic_absorb(25.0, Some(0), 5.0, true, false),
            20.0,
        );
        for bypasses_magic in [false, true] {
            close(
                damage_after_magic_absorb(25.0, Some(0), 5.0, bypasses_magic, true),
                25.0,
            );
        }
        close(
            damage_after_magic_absorb(25.0, None, 5.0, false, false),
            20.0,
        );
    }

    #[test]
    fn knockback_resistance_clamps_to_the_unit_interval() {
        for (resistance, expected) in [(-0.5, 0.4), (0.0, 0.4), (0.5, 0.2), (1.0, 0.0), (1.5, 0.0)]
        {
            assert_eq!(knockback_after_resistance(0.4, resistance), expected);
        }
    }

    #[test]
    fn mace_smash_eligibility_and_damage() {
        assert!(!can_mace_smash(1.5, false));
        assert!(can_mace_smash(1.5_f32.next_up(), false));
        assert!(!can_mace_smash(10.0, true));
        for (distance, expected) in [
            (0.0, 0.0),
            (2.5, 10.0),
            (3.0, 12.0),
            (5.0, 16.0),
            (8.0, 22.0),
            (10.0, 24.0),
        ] {
            assert_eq!(mace_smash_bonus_damage(distance), expected);
        }
    }

    #[test]
    fn mace_smash_knockback_falls_off_linearly_with_distance() {
        let unit = f64::from(0.7_f32);
        assert_eq!(mace_smash_knockback_power(0.0, 3.5), 3.5 * unit);
        assert_eq!(mace_smash_knockback_power(4.0, 3.5), 1.5 * unit);
        assert_eq!(mace_smash_knockback_power(12.25, 3.5), 0.0);
        assert_eq!(mace_smash_knockback_power(16.0, 3.5), 0.0);
    }

    fn hit(timestamp: i64, message_id: &str, damage: f32) -> CombatEntry {
        CombatEntry {
            timestamp,
            message_id: message_id.into(),
            damage,
            ..CombatEntry::default()
        }
    }

    fn attack(timestamp: i64, attacker_id: i32, player: bool, damage: f32) -> CombatEntry {
        CombatEntry {
            source_id: Some(attacker_id + 100),
            attacker_id: Some(attacker_id),
            attacker_name: Some(format!("Attacker {attacker_id}")),
            attacker_is_living: true,
            attacker_is_player: player,
            ..hit(timestamp, if player { "player" } else { "mob" }, damage)
        }
    }

    #[test]
    fn environmental_damage_uses_the_short_timeout() {
        let mut tracker = CombatTracker::new();
        assert_eq!(tracker.combat_duration(10), 0);
        assert_eq!(tracker.death_message_key(None), "death.attack.generic");
        tracker.record_damage(hit(10, "lava", 3.0), true);
        assert!(!tracker.is_in_combat());
        assert_eq!(tracker.last_attacker(), None);
        tracker.recheck_status(110, true);
        assert_eq!(tracker.entries().len(), 1);
        tracker.recheck_status(111, true);
        assert!(tracker.entries().is_empty());
    }

    #[test]
    fn combat_timeout_uses_the_latest_damage_and_death_ends_combat() {
        let mut tracker = CombatTracker::new();
        tracker.record_damage(attack(20, 1, true, 6.0), true);
        tracker.record_damage(hit(40, "lava", 2.0), true);
        assert!(tracker.is_in_combat());
        assert_eq!(tracker.last_attacker(), Some(1));
        assert_eq!(tracker.entries()[0].source_id, Some(101));
        tracker.recheck_status(340, true);
        assert_eq!(tracker.combat_duration(340), 320);
        tracker.recheck_status(341, true);
        assert!(!tracker.is_in_combat());
        assert!(tracker.entries().is_empty());
        assert_eq!(tracker.combat_duration(400), 321);
        assert_eq!(tracker.last_attacker(), None);

        tracker.record_damage(attack(400, 2, false, 4.0), true);
        tracker.recheck_status(403, false);
        assert_eq!(tracker.combat_duration(410), 3);
        assert!(!tracker.is_in_combat());
        assert!(tracker.entries().is_empty());
    }

    #[test]
    fn recording_damage_expires_preceding_entries_and_keeps_fatal_hits() {
        let mut tracker = CombatTracker::new();
        tracker.record_damage(hit(4, "lava", 6.0), true);
        tracker.record_damage(attack(105, 1, true, 2.0), true);
        assert_eq!(tracker.entries().len(), 1);
        tracker.record_damage(attack(107, 2, false, 8.0), false);
        assert!(!tracker.is_in_combat());
        assert_eq!(tracker.entries().len(), 1);
        assert_eq!(tracker.last_attacker(), Some(2));
        assert_eq!(tracker.death_message_key(None), "death.attack.mob");
    }

    #[test]
    fn kill_credit_prefers_a_player_at_one_third_of_the_largest_hit() {
        let mut tracker = CombatTracker::new();
        tracker.record_damage(attack(10, 1, false, 9.0), true);
        tracker.record_damage(attack(11, 2, true, 2.0), true);
        assert_eq!(tracker.killer_entry().unwrap().attacker_id, Some(1));
        tracker.record_damage(attack(12, 2, true, 3.0), true);
        tracker.record_damage(attack(13, 3, false, 2.0), true);
        assert_eq!(tracker.killer_entry().unwrap().attacker_id, Some(2));
        assert_eq!(tracker.last_attacker(), Some(3));
    }

    #[test]
    fn death_message_keys_for_attacks_environment_and_intentional_game_design() {
        let mut tracker = CombatTracker::new();
        tracker.record_damage(hit(9, "lava", 3.0), true);
        assert_eq!(tracker.death_message_key(None), "death.attack.lava");
        assert_eq!(
            tracker.death_message_key(Some("Alex")),
            "death.attack.lava.player"
        );

        let mut attacker = attack(10, 1, true, 6.0);
        tracker.record_damage(attacker.clone(), true);
        assert_eq!(tracker.death_message_key(None), "death.attack.player");
        attacker.timestamp = 11;
        attacker.attacker_item_name = Some("Smasher".into());
        tracker.record_damage(attacker, true);
        assert_eq!(tracker.death_message_key(None), "death.attack.player.item");
        tracker.record_damage(hit(12, "lava", 3.0), true);
        assert_eq!(tracker.death_message_key(None), "death.attack.lava.player");

        tracker.record_damage(
            CombatEntry {
                death_message_type: DeathMessageType::IntentionalGameDesign,
                ..hit(13, "badRespawnPoint", 10.0)
            },
            true,
        );
        assert_eq!(
            tracker.death_message_key(None),
            "death.attack.badRespawnPoint.message"
        );
    }

    #[test]
    fn fall_death_keys_distinguish_accidents_assists_and_finishes() {
        let fall = CombatEntry {
            death_message_type: DeathMessageType::FallVariants,
            fall_location: Some(FallLocation::Ladder),
            fall_distance: 6.0,
            is_fall: true,
            ..hit(12, "fall", 2.0)
        };
        let mut tracker = CombatTracker::new();
        tracker.record_damage(fall.clone(), true);
        assert_eq!(
            tracker.death_message_key(None),
            "death.fell.accident.ladder"
        );

        let mut tracker = CombatTracker::new();
        let mut attacker = attack(11, 1, true, 3.0);
        attacker.attacker_item_name = Some("Smasher".into());
        tracker.record_damage(attacker.clone(), true);
        tracker.record_damage(fall.clone(), true);
        assert_eq!(tracker.death_message_key(None), "death.fell.assist.item");

        let mut tracker = CombatTracker::new();
        tracker.record_damage(attacker.clone(), true);
        tracker.record_damage(
            CombatEntry {
                attacker_id: attacker.attacker_id,
                attacker_name: attacker.attacker_name,
                attacker_item_name: attacker.attacker_item_name,
                ..fall
            },
            true,
        );
        assert_eq!(tracker.death_message_key(None), "death.fell.finish.item");
    }

    #[test]
    fn forced_fall_attribution_and_location_fallback_use_the_significant_entry() {
        let mut tracker = CombatTracker::new();
        let climb = CombatEntry {
            fall_location: Some(FallLocation::Vines),
            ..hit(10, "cactus", 6.0)
        };
        let fall = CombatEntry {
            death_message_type: DeathMessageType::FallVariants,
            is_fall: true,
            fall_distance: 5.0,
            ..hit(11, "fall", 2.0)
        };
        tracker.record_damage(climb, true);
        tracker.record_damage(fall.clone(), true);
        assert_eq!(tracker.death_message_key(None), "death.fell.killer");

        let mut tracker = CombatTracker::new();
        tracker.record_damage(attack(10, 1, false, 1.0), true);
        tracker.record_damage(
            CombatEntry {
                is_fall: false,
                fall_distance: 0.0,
                always_most_significant_fall: true,
                ..fall
            },
            true,
        );
        assert_eq!(tracker.death_message_key(None), "death.fell.assist");
    }
}
