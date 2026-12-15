//! Pig variants, riding, and lightning conversion.

use super::cow::SavedVariants;
use super::variant::{RegistryEntry, SpawnContext, VariantUtils};
use super::{Dimensions, Goal, RandomSource, Sound};

pub use super::registries::pig::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PigInteraction {
    Mount,
    HandledByAnimal,
    EquipSaddle,
    Pass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightningResult {
    BaseLightning,
    Cancelled,
    Convert(ZombifiedPiglin),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZombifiedPiglin {
    pub entity_type: &'static str,
    pub spawn_reason: &'static str,
    pub keep_equipment: bool,
    pub preserve_can_pick_up_loot: bool,
    pub populate_default_equipment: bool,
    pub persistent: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Steering {
    elapsed: u64,
    total: u32,
    boosting: bool,
}

impl Steering {
    pub fn boost(&mut self, random: &mut impl RandomSource) -> bool {
        if self.boosting {
            return false;
        }
        let Some(duration) = u32::try_from(random.index(841))
            .ok()
            .filter(|&draw| draw < 841)
        else {
            return false;
        };
        self.sync(duration + 140);
        true
    }

    pub fn sync(&mut self, total: u32) {
        self.total = total;
        self.elapsed = 0;
        self.boosting = true;
    }

    pub fn total(&self) -> u32 {
        self.total
    }

    pub fn tick(&mut self) {
        if self.boosting {
            let expired = self.elapsed > u64::from(self.total);
            self.elapsed += 1;
            self.boosting = !expired;
        }
    }

    pub fn factor(&self) -> f32 {
        if !self.boosting {
            return 1.0;
        }
        // Mth.sin quantizes the angle to a 65,536-entry sine table.
        let radians = self.elapsed as f32 / self.total as f32 * std::f32::consts::PI;
        let index = (radians * 10_430.378) as i32 & 65_535;
        let sine = (f64::from(index) * std::f64::consts::TAU / 65_536.0).sin() as f32;
        1.0 + 1.15 * sine
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pig {
    pub baby: bool,
    pub alive: bool,
    pub saddled: bool,
    pub steering: Steering,
    pub variant: &'static RegistryEntry<PigVariant>,
    pub sound_variant: &'static RegistryEntry<PigSoundVariant>,
}

impl Default for Pig {
    fn default() -> Self {
        Self {
            baby: false,
            alive: true,
            saddled: false,
            steering: Steering::default(),
            variant: &VARIANTS[0],
            sound_variant: &SOUND_VARIANTS[0],
        }
    }
}

impl Pig {
    pub const FOOD_TAG: &str = "minecraft:pig_food";
    pub const MAX_HEALTH: f64 = 10.0;
    pub const MOVEMENT_SPEED: f64 = 0.25;
    pub const SADDLE_SOUND: Sound = Sound::new("minecraft:entity.pig.saddle", 1.0, 1.0);
    pub const RIDDEN_INPUT: [f64; 3] = [0.0, 0.0, 1.0];
    pub const GOALS: [(u8, Goal); 9] = [
        (0, Goal::Float),
        (1, Goal::Panic(1.25)),
        (3, Goal::Breed(1.0)),
        (
            4,
            Goal::Tempt {
                speed: 1.2,
                ingredient: "minecraft:carrot_on_a_stick",
                scared_by_movement: false,
            },
        ),
        (
            4,
            Goal::Tempt {
                speed: 1.2,
                ingredient: "#minecraft:pig_food",
                scared_by_movement: false,
            },
        ),
        (5, Goal::FollowParent(1.1)),
        (6, Goal::WaterAvoidingRandomStroll(1.0)),
        (7, Goal::LookAtPlayer(6.0)),
        (8, Goal::RandomLookAround),
    ];

    pub fn with_registries(
        variants: &'static [RegistryEntry<PigVariant>],
        sounds: &'static [RegistryEntry<PigSoundVariant>],
    ) -> Option<Self> {
        Some(Self {
            variant: VariantUtils::get_default_or_any(variants, DEFAULT)?,
            sound_variant: VariantUtils::get_default_or_any(sounds, "minecraft:classic")?,
            ..Self::default()
        })
    }

    pub fn finalize_spawn(
        &mut self,
        variants: &'static [RegistryEntry<PigVariant>],
        sounds: &'static [RegistryEntry<PigSoundVariant>],
        context: &SpawnContext<'_>,
        random: &mut impl RandomSource,
    ) {
        if let Some(entry) = VariantUtils::select_variant_to_spawn(variants, random, context) {
            self.variant = entry;
        }
        if let Some(entry) = VariantUtils::pick_random_sound_variant(sounds, random) {
            self.sound_variant = entry;
        }
    }

    pub fn save_variants(&self) -> SavedVariants<'static> {
        SavedVariants {
            variant: Some(self.variant.id),
            sound_variant: Some(self.sound_variant.id),
        }
    }

    pub fn load_variants(
        &mut self,
        saved: SavedVariants<'_>,
        variants: &'static [RegistryEntry<PigVariant>],
        sounds: &'static [RegistryEntry<PigSoundVariant>],
    ) {
        if let Some(entry) = VariantUtils::read_variant(variants, saved.variant) {
            self.variant = entry;
        }
        if let Some(entry) = VariantUtils::read_variant(sounds, saved.sound_variant) {
            self.sound_variant = entry;
        }
    }

    pub fn inherit_variant(
        &self,
        mate: &Self,
        random: &mut impl RandomSource,
    ) -> &'static RegistryEntry<PigVariant> {
        if random.index(2) == 0 {
            mate.variant
        } else {
            self.variant
        }
    }

    pub fn can_use_saddle_slot(&self) -> bool {
        self.alive && !self.baby
    }

    pub fn interact(
        &self,
        held_item_is_food: bool,
        has_passenger: bool,
        secondary_use: bool,
        animal_interaction: impl FnOnce() -> bool,
        equippable_in_saddle_slot: bool,
    ) -> PigInteraction {
        if !held_item_is_food && self.saddled && !has_passenger && !secondary_use {
            PigInteraction::Mount
        } else if animal_interaction() {
            PigInteraction::HandledByAnimal
        } else if equippable_in_saddle_slot && self.can_use_saddle_slot() && !self.saddled {
            PigInteraction::EquipSaddle
        } else {
            PigInteraction::Pass
        }
    }

    pub fn equip_saddle(&mut self) -> Option<Sound> {
        if self.saddled || !self.can_use_saddle_slot() {
            return None;
        }
        self.saddled = true;
        Some(Self::SADDLE_SOUND)
    }

    pub fn is_controlled_by_player(
        &self,
        first_passenger_is_player: bool,
        holding_carrot_on_a_stick: bool,
    ) -> bool {
        self.saddled && first_passenger_is_player && holding_carrot_on_a_stick
    }

    pub fn tick_ridden(&mut self, rider_yaw: f32, rider_pitch: f32) -> [f32; 2] {
        self.steering.tick();
        [rider_yaw, rider_pitch * 0.5]
    }

    pub fn ridden_speed(&self, movement_speed: f64) -> f32 {
        (movement_speed * 0.225 * f64::from(self.steering.factor())) as f32
    }

    /// The caller commits the returned conversion and removes this pig once the new entity spawns.
    pub fn thunder_hit(
        &self,
        peaceful: bool,
        can_convert: bool,
        zap_event_allowed: bool,
    ) -> LightningResult {
        if peaceful || !can_convert {
            return LightningResult::BaseLightning;
        }
        if !zap_event_allowed {
            return LightningResult::Cancelled;
        }
        LightningResult::Convert(ZombifiedPiglin {
            entity_type: "minecraft:zombified_piglin",
            spawn_reason: "LIGHTNING",
            keep_equipment: false,
            preserve_can_pick_up_loot: true,
            populate_default_equipment: true,
            persistent: true,
        })
    }

    pub fn dimensions(&self) -> Dimensions {
        if self.baby {
            Dimensions {
                width: 0.45,
                height: 0.45,
                eye_height: 0.40625,
                passenger_y: Some(0.5),
            }
        } else {
            Dimensions {
                width: 0.9,
                height: 0.9,
                eye_height: 0.9 * 0.85,
                passenger_y: Some(0.86875),
            }
        }
    }

    pub fn leash_offset(&self) -> [f64; 3] {
        let dimensions = self.dimensions();
        [
            0.0,
            f64::from(0.6 * dimensions.eye_height),
            f64::from(dimensions.width * 0.4),
        ]
    }

    pub fn sound_set(&self) -> &PigSoundSet {
        self.sound_variant.value.for_age(self.baby)
    }
}
