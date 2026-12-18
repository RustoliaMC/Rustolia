//! `org.bukkit.potion` potion types, data and effect categories.

/// `org.bukkit.potion.PotionType`: the built-in potion kinds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PotionType {
    Awkward,
    FireResistance,
    Harming,
    Healing,
    Infested,
    Invisibility,
    Leaping,
    LongFireResistance,
    LongInvisibility,
    LongLeaping,
    LongNightVision,
    LongPoison,
    LongRegeneration,
    LongSlowFalling,
    LongSlowness,
    LongStrength,
    LongSwiftness,
    LongTurtleMaster,
    LongWaterBreathing,
    LongWeakness,
    Luck,
    Mundane,
    NightVision,
    Oozing,
    Poison,
    Regeneration,
    SlowFalling,
    Slowness,
    Strength,
    StrongHarming,
    StrongHealing,
    StrongLeaping,
    StrongPoison,
    StrongRegeneration,
    StrongSlowness,
    StrongStrength,
    StrongSwiftness,
    StrongTurtleMaster,
    Swiftness,
    Thick,
    TurtleMaster,
    Water,
    WaterBreathing,
    Weakness,
    Weaving,
    WindCharged,
}

impl PotionType {
    /// The `minecraft` registry key for this potion type.
    pub const fn key(self) -> &'static str {
        match self {
            PotionType::Awkward => "awkward",
            PotionType::FireResistance => "fire_resistance",
            PotionType::Harming => "harming",
            PotionType::Healing => "healing",
            PotionType::Infested => "infested",
            PotionType::Invisibility => "invisibility",
            PotionType::Leaping => "leaping",
            PotionType::LongFireResistance => "long_fire_resistance",
            PotionType::LongInvisibility => "long_invisibility",
            PotionType::LongLeaping => "long_leaping",
            PotionType::LongNightVision => "long_night_vision",
            PotionType::LongPoison => "long_poison",
            PotionType::LongRegeneration => "long_regeneration",
            PotionType::LongSlowFalling => "long_slow_falling",
            PotionType::LongSlowness => "long_slowness",
            PotionType::LongStrength => "long_strength",
            PotionType::LongSwiftness => "long_swiftness",
            PotionType::LongTurtleMaster => "long_turtle_master",
            PotionType::LongWaterBreathing => "long_water_breathing",
            PotionType::LongWeakness => "long_weakness",
            PotionType::Luck => "luck",
            PotionType::Mundane => "mundane",
            PotionType::NightVision => "night_vision",
            PotionType::Oozing => "oozing",
            PotionType::Poison => "poison",
            PotionType::Regeneration => "regeneration",
            PotionType::SlowFalling => "slow_falling",
            PotionType::Slowness => "slowness",
            PotionType::Strength => "strength",
            PotionType::StrongHarming => "strong_harming",
            PotionType::StrongHealing => "strong_healing",
            PotionType::StrongLeaping => "strong_leaping",
            PotionType::StrongPoison => "strong_poison",
            PotionType::StrongRegeneration => "strong_regeneration",
            PotionType::StrongSlowness => "strong_slowness",
            PotionType::StrongStrength => "strong_strength",
            PotionType::StrongSwiftness => "strong_swiftness",
            PotionType::StrongTurtleMaster => "strong_turtle_master",
            PotionType::Swiftness => "swiftness",
            PotionType::Thick => "thick",
            PotionType::TurtleMaster => "turtle_master",
            PotionType::Water => "water",
            PotionType::WaterBreathing => "water_breathing",
            PotionType::Weakness => "weakness",
            PotionType::Weaving => "weaving",
            PotionType::WindCharged => "wind_charged",
        }
    }

    /// Whether an extended (`long_`) variant exists; matches the
    /// internal `InternalPotionData#isExtendable`.
    pub const fn is_extendable(self) -> bool {
        matches!(
            self,
            PotionType::FireResistance
                | PotionType::Invisibility
                | PotionType::Leaping
                | PotionType::NightVision
                | PotionType::Poison
                | PotionType::Regeneration
                | PotionType::SlowFalling
                | PotionType::Slowness
                | PotionType::Strength
                | PotionType::Swiftness
                | PotionType::TurtleMaster
                | PotionType::WaterBreathing
                | PotionType::Weakness
        )
    }

    /// Whether a strengthened (`strong_`) variant exists; matches the
    /// internal `InternalPotionData#isUpgradeable`.
    pub const fn is_upgradeable(self) -> bool {
        matches!(
            self,
            PotionType::Harming
                | PotionType::Healing
                | PotionType::Leaping
                | PotionType::Poison
                | PotionType::Regeneration
                | PotionType::Slowness
                | PotionType::Strength
                | PotionType::Swiftness
                | PotionType::TurtleMaster
        )
    }
}

/// `PotionEffectTypeCategory`: the coarse category of an effect (`NEUTRAL`
/// category grouping is a host concept).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PotionEffectTypeCategory {
    Beneficial,
    Harmful,
    Neutral,
}

/// A marker for an effect type that simply wraps another effect type
/// (`PotionEffectTypeWrapper`). `get_type` returns the wrapped identity.
pub trait PotionEffectTypeWrapper {
    /// `getType`: the wrapped effect type identifier.
    fn effect_type(&self) -> &str;
}

/// Errors raised by [`PotionData`] construction, mirroring the `Preconditions`
/// checks in the Java constructor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PotionDataError {
    UpgradedNonUpgradeable,
    ExtendedNonExtendable,
    BothExtendedAndUpgraded,
    StrongTypeDirect,
    LongTypeDirect,
}

/// `org.bukkit.potion.PotionData`: a base type plus the extended/upgraded flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PotionData {
    potion_type: PotionType,
    extended: bool,
    upgraded: bool,
}

impl PotionData {
    /// Build potion data, validating the flags against the type exactly as the
    /// Java constructor's `Preconditions` checks do.
    pub fn new(
        potion_type: PotionType,
        extended: bool,
        upgraded: bool,
    ) -> Result<Self, PotionDataError> {
        if upgraded && !potion_type.is_upgradeable() {
            return Err(PotionDataError::UpgradedNonUpgradeable);
        }
        if extended && !potion_type.is_extendable() {
            return Err(PotionDataError::ExtendedNonExtendable);
        }
        if upgraded && extended {
            return Err(PotionDataError::BothExtendedAndUpgraded);
        }
        let key = potion_type.key();
        if key.starts_with("strong_") {
            return Err(PotionDataError::StrongTypeDirect);
        }
        if key.starts_with("long_") {
            return Err(PotionDataError::LongTypeDirect);
        }
        Ok(PotionData {
            potion_type,
            extended,
            upgraded,
        })
    }

    pub fn potion_type(&self) -> PotionType {
        self.potion_type
    }

    pub fn is_upgraded(&self) -> bool {
        self.upgraded
    }

    pub fn is_extended(&self) -> bool {
        self.extended
    }
}

/// `org.bukkit.potion.PotionBrewer`: the brewing service. Mix registration is
/// host-supplied, so only the recipe-list query is modelled.
pub trait PotionBrewer {
    /// `resetPotionMixes`: clear custom mixes.
    fn reset_potion_mixes(&mut self);
    /// `getEffects`: the effects a `(type, upgraded, extended)` potion grants.
    fn effects(&self, potion: PotionData) -> Vec<String>;
}
