#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MoonPhase {
    FullMoon = 0,
    WaningGibbous = 1,
    LastQuarter = 2,
    WaningCrescent = 3,
    NewMoon = 4,
    WaxingCrescent = 5,
    FirstQuarter = 6,
    WaxingGibbous = 7,
}

impl MoonPhase {
    pub const ORDERED: [Self; 8] = [
        Self::FullMoon,
        Self::WaningGibbous,
        Self::LastQuarter,
        Self::WaningCrescent,
        Self::NewMoon,
        Self::WaxingCrescent,
        Self::FirstQuarter,
        Self::WaxingGibbous,
    ];
    pub const TICKS_PER_DAY: i64 = 24_000;

    /// Mirrors Paper's day lookup, including Java's signed remainder for negative days.
    pub fn get_phase(day: i64) -> Option<Self> {
        Self::ORDERED.get((day % 8) as usize).copied()
    }

    /// Computes the phase on the built-in eight-day Overworld moon cycle.
    pub fn from_full_time(full_time: i64) -> Option<Self> {
        Self::get_phase(full_time / Self::TICKS_PER_DAY)
    }
}

pub mod chunk {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ChunkGenerationState {
        NotGenerated,
        Partial,
        Outdated,
        Generated,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct FlaggedComplete<T> {
        pub value: T,
        pub complete: bool,
    }
}

pub mod damagesource {
    use super::super::text::Component;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum FallLocationType {
        Generic,
        Ladder,
        Vines,
        WeepingVines,
        TwistingVines,
        Scaffolding,
        OtherClimbable,
        Water,
    }

    impl FallLocationType {
        pub const fn id(self) -> &'static str {
            match self {
                Self::Generic => "generic",
                Self::Ladder => "ladder",
                Self::Vines => "vines",
                Self::WeepingVines => "weeping_vines",
                Self::TwistingVines => "twisting_vines",
                Self::Scaffolding => "scaffolding",
                Self::OtherClimbable => "other_climbable",
                Self::Water => "water",
            }
        }
        pub fn translation_key(self) -> String {
            format!("death.fell.accident.{}", self.id())
        }
    }

    #[derive(Debug, Clone, PartialEq)]
    pub struct CombatEntry<D> {
        pub damage_source: D,
        pub damage: f32,
        pub fall_location_type: Option<FallLocationType>,
        pub fall_distance: f32,
    }
    impl<D> CombatEntry<D> {
        pub const fn new(
            damage_source: D,
            damage: f32,
            fall_location_type: Option<FallLocationType>,
            fall_distance: f32,
        ) -> Self {
            Self {
                damage_source,
                damage,
                fall_location_type,
                fall_distance,
            }
        }
        pub fn for_entity(
            entity: &impl CombatTracker<DamageSource = D>,
            damage_source: D,
            damage: f32,
            fall_distance: f32,
        ) -> Self {
            Self::new(
                damage_source,
                damage,
                entity.calculate_fall_location_type(),
                fall_distance,
            )
        }
    }

    pub trait CombatTracker {
        type Entity;
        type DamageSource;
        fn entity(&self) -> &Self::Entity;
        fn combat_entries(&self) -> &[CombatEntry<Self::DamageSource>];
        fn set_combat_entries(&mut self, entries: Vec<CombatEntry<Self::DamageSource>>);
        fn compute_most_significant_fall(&self) -> Option<&CombatEntry<Self::DamageSource>>;
        fn is_in_combat(&self) -> bool;
        fn is_taking_damage(&self) -> bool;
        fn combat_duration(&self) -> i32;
        fn add_combat_entry(&mut self, entry: CombatEntry<Self::DamageSource>);
        fn death_message(&self) -> Component;
        fn reset_combat_state(&mut self);
        fn calculate_fall_location_type(&self) -> Option<FallLocationType>;
        fn last_damage_time(&self) -> i32;
    }
}

pub mod flag {
    use super::super::Key;
    use std::collections::BTreeSet;

    pub type FeatureFlag = Key;

    pub trait FeatureDependant {
        fn required_features(&self) -> BTreeSet<FeatureFlag>;
    }
    pub trait FeatureFlagProvider {
        type Dependant;
        fn required_features(&self, dependant: &Self::Dependant) -> BTreeSet<FeatureFlag>;
    }
    pub trait FeatureFlagSetHolder {
        fn feature_flags(&self) -> &BTreeSet<FeatureFlag>;
        fn is_enabled(&self, dependant: &impl FeatureDependant) -> bool {
            dependant
                .required_features()
                .is_subset(self.feature_flags())
        }
    }

    impl FeatureDependant for super::super::datapack::DiscoveredDatapack {
        fn required_features(&self) -> BTreeSet<FeatureFlag> {
            self.required_features.clone()
        }
    }
}
