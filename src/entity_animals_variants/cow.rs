//! Cow and mooshroom entity behavior. Results carry the changes the caller
//! applies to inventories, entities and the world.

use super::variant::{RegistryEntry, SpawnContext, VariantUtils};
use super::{Dimensions, Goal, RandomSource, Sound};

pub use super::registries::cow::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbstractCow {
    pub baby: bool,
}

impl AbstractCow {
    pub const MAX_HEALTH: f64 = 10.0;
    pub const MOVEMENT_SPEED: f64 = 0.2_f32 as f64;
    pub const SOUND_VOLUME: f32 = 0.4;
    pub const FOOD_TAG: &str = "minecraft:cow_food";
    pub const GOALS: [(u8, Goal); 8] = [
        (0, Goal::Float),
        (1, Goal::Panic(2.0)),
        (2, Goal::Breed(1.0)),
        (
            3,
            Goal::Tempt {
                speed: 1.25,
                ingredient: "#minecraft:cow_food",
                scared_by_movement: false,
            },
        ),
        (4, Goal::FollowParent(1.25)),
        (5, Goal::WaterAvoidingRandomStroll(1.0)),
        (6, Goal::LookAtPlayer(6.0)),
        (7, Goal::RandomLookAround),
    ];
    pub const ADULT_DIMENSIONS: Dimensions = Dimensions {
        width: 0.9,
        height: 1.4,
        eye_height: 1.3,
        passenger_y: Some(1.36875),
    };

    pub const fn dimensions(self) -> Dimensions {
        if self.baby {
            Dimensions {
                width: 0.45,
                height: 0.7,
                eye_height: 0.665,
                passenger_y: Some(1.36875 / 2.0),
            }
        } else {
            Self::ADULT_DIMENSIONS
        }
    }

    pub fn milk(self, item: &str, fill_event_allowed: bool) -> Option<MilkBucket> {
        (!self.baby && item == "minecraft:bucket" && fill_event_allowed).then_some(MilkBucket {
            item: "minecraft:milk_bucket",
            sound: Sound::new("minecraft:entity.cow.milk", 1.0, 1.0),
        })
    }

    pub fn sound_set(self) -> &'static CowSoundVariant {
        &SOUND_VARIANTS[0].value
    }

    pub fn step_sound(self, sounds: &CowSoundVariant) -> Sound {
        Sound::new(sounds.step_sound, 0.15, 1.0)
    }
}

const BABY_DIMENSIONS: Dimensions = Dimensions {
    width: 0.45,
    height: 0.7,
    eye_height: 0.69,
    passenger_y: Some(0.75),
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MilkBucket {
    pub item: &'static str,
    pub sound: Sound,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cow {
    pub base: AbstractCow,
    pub variant: &'static RegistryEntry<CowVariant>,
    pub sound_variant: &'static RegistryEntry<CowSoundVariant>,
}

impl Default for Cow {
    fn default() -> Self {
        Self {
            base: AbstractCow::default(),
            variant: &VARIANTS[0],
            sound_variant: &SOUND_VARIANTS[0],
        }
    }
}

impl Cow {
    pub fn with_registries(
        variants: &'static [RegistryEntry<CowVariant>],
        sounds: &'static [RegistryEntry<CowSoundVariant>],
    ) -> Option<Self> {
        Some(Self {
            base: AbstractCow::default(),
            variant: VariantUtils::get_default_or_any(variants, DEFAULT)?,
            sound_variant: VariantUtils::get_default_or_any(sounds, "minecraft:classic")?,
        })
    }

    pub fn finalize_spawn(
        &mut self,
        variants: &'static [RegistryEntry<CowVariant>],
        sounds: &'static [RegistryEntry<CowSoundVariant>],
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
        variants: &'static [RegistryEntry<CowVariant>],
        sounds: &'static [RegistryEntry<CowSoundVariant>],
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
    ) -> &'static RegistryEntry<CowVariant> {
        if random.index(2) == 0 {
            mate.variant
        } else {
            self.variant
        }
    }

    pub fn dimensions(&self) -> Dimensions {
        if self.base.baby {
            BABY_DIMENSIONS
        } else {
            self.base.dimensions()
        }
    }

    pub fn sound_set(&self) -> &CowSoundVariant {
        &self.sound_variant.value
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SavedVariants<'a> {
    pub variant: Option<&'a str>,
    pub sound_variant: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum MushroomVariant {
    #[default]
    Red,
    Brown,
}

impl MushroomVariant {
    pub const fn by_id(id: i32) -> Self {
        if id <= 0 { Self::Red } else { Self::Brown }
    }

    pub const fn id(self) -> u8 {
        self as u8
    }

    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Brown => "brown",
        }
    }

    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "red" => Some(Self::Red),
            "brown" => Some(Self::Brown),
            _ => None,
        }
    }

    pub const fn mushroom(self) -> &'static str {
        match self {
            Self::Red => "minecraft:red_mushroom",
            Self::Brown => "minecraft:brown_mushroom",
        }
    }

    pub const fn flip(self) -> Self {
        match self {
            Self::Red => Self::Brown,
            Self::Brown => Self::Red,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StewEffect {
    pub effect: String,
    pub duration_ticks: i32,
}

/// Built-in items whose blocks supply suspicious stew effects.
pub fn flower_effect(item: &str) -> Option<StewEffect> {
    let (effect, duration_ticks) = match item {
        "minecraft:dandelion" | "minecraft:golden_dandelion" | "minecraft:blue_orchid" => {
            ("minecraft:saturation", 7)
        }
        "minecraft:poppy" | "minecraft:torchflower" => ("minecraft:night_vision", 100),
        "minecraft:allium" => ("minecraft:fire_resistance", 60),
        "minecraft:azure_bluet" | "minecraft:open_eyeblossom" => ("minecraft:blindness", 220),
        "minecraft:closed_eyeblossom" => ("minecraft:nausea", 140),
        "minecraft:red_tulip"
        | "minecraft:orange_tulip"
        | "minecraft:white_tulip"
        | "minecraft:pink_tulip" => ("minecraft:weakness", 140),
        "minecraft:oxeye_daisy" => ("minecraft:regeneration", 140),
        "minecraft:cornflower" => ("minecraft:jump_boost", 100),
        "minecraft:wither_rose" => ("minecraft:wither", 140),
        "minecraft:lily_of_the_valley" => ("minecraft:poison", 220),
        _ => return None,
    };
    Some(StewEffect {
        effect: effect.into(),
        duration_ticks,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum MushroomInteraction {
    Pass,
    MilkBucket(MilkBucket),
    Stew {
        effects: Option<Vec<StewEffect>>,
        sound: Sound,
    },
    AteFlower {
        sound: Sound,
        effect_particles: u8,
    },
    AlreadyFed {
        smoke_particles: u8,
    },
    Sheared {
        sound: Sound,
        drops: Vec<&'static str>,
        tool_damage: u8,
        conversion: MooshroomConversion,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MooshroomConversion {
    pub entity_type: &'static str,
    pub reason: &'static str,
    pub keep_equipment: bool,
    pub preserve_can_pick_up_loot: bool,
    pub explosion_particles: u8,
}

impl MushroomInteraction {
    pub fn stew_item(&self) -> Option<&'static str> {
        match self {
            Self::Stew {
                effects: Some(_), ..
            } => Some("minecraft:suspicious_stew"),
            Self::Stew { effects: None, .. } => Some("minecraft:mushroom_stew"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MushroomCow {
    pub base: AbstractCow,
    pub variant: MushroomVariant,
    pub stew_effects: Option<Vec<StewEffect>>,
    last_lightning: Option<u128>,
}

impl MushroomCow {
    pub const TAG_TYPE: &str = "Type";
    pub const TAG_STEW_EFFECTS: &str = "stew_effects";
    pub const SPAWNABLE_ON_TAG: &str = "minecraft:mooshrooms_spawnable_on";
    pub const SHEARING_LOOT_TABLE: &str = "minecraft:shearing/mooshroom";

    pub fn dimensions(&self) -> Dimensions {
        if self.base.baby {
            BABY_DIMENSIONS
        } else {
            self.base.dimensions()
        }
    }

    pub fn check_spawn(spawnable_ground: bool, raw_brightness: u8) -> bool {
        spawnable_ground && raw_brightness > 8
    }

    pub fn walk_target_value(mycelium_below: bool, light_cost: f32) -> f32 {
        if mycelium_below { 10.0 } else { light_cost }
    }

    pub fn thunder_hit(&mut self, lightning_uuid: u128) -> Option<Sound> {
        if self.last_lightning == Some(lightning_uuid) {
            return None;
        }
        self.variant = self.variant.flip();
        self.last_lightning = Some(lightning_uuid);
        Some(Sound::new("minecraft:entity.mooshroom.convert", 2.0, 1.0))
    }

    pub fn ready_for_shearing(&self) -> bool {
        !self.base.baby
    }

    pub fn default_shear_drops(&self) -> Vec<&'static str> {
        vec![self.variant.mushroom(); 5]
    }

    /// The caller applies inventory changes and commits any entity conversion.
    /// The shear adapter can supply replacement drops or cancel the interaction.
    pub fn interact(
        &mut self,
        item: &str,
        milk_allowed: bool,
        shear_event: impl FnOnce(Vec<&'static str>) -> Option<Vec<&'static str>>,
        item_effects: Option<Vec<StewEffect>>,
    ) -> MushroomInteraction {
        if self.base.baby {
            return MushroomInteraction::Pass;
        }
        match item {
            "minecraft:bowl" => {
                let effects = self.stew_effects.take();
                let sound = if effects.is_some() {
                    "minecraft:entity.mooshroom.suspicious_milk"
                } else {
                    "minecraft:entity.mooshroom.milk"
                };
                MushroomInteraction::Stew {
                    effects,
                    sound: Sound::new(sound, 1.0, 1.0),
                }
            }
            "minecraft:shears" => match shear_event(self.default_shear_drops()) {
                Some(drops) => MushroomInteraction::Sheared {
                    sound: Sound::new("minecraft:entity.mooshroom.shear", 1.0, 1.0),
                    drops,
                    tool_damage: 1,
                    conversion: MooshroomConversion {
                        entity_type: "minecraft:cow",
                        reason: "SHEARED",
                        keep_equipment: false,
                        preserve_can_pick_up_loot: false,
                        explosion_particles: 1,
                    },
                },
                None => MushroomInteraction::Pass,
            },
            "minecraft:bucket" => self
                .base
                .milk(item, milk_allowed)
                .map_or(MushroomInteraction::Pass, MushroomInteraction::MilkBucket),
            _ if self.variant == MushroomVariant::Brown => {
                let Some(effects) =
                    item_effects.or_else(|| flower_effect(item).map(|effect| vec![effect]))
                else {
                    return MushroomInteraction::Pass;
                };
                if self.stew_effects.is_some() {
                    return MushroomInteraction::AlreadyFed { smoke_particles: 2 };
                }
                self.stew_effects = Some(effects);
                MushroomInteraction::AteFlower {
                    sound: Sound::new("minecraft:entity.mooshroom.eat", 2.0, 1.0),
                    effect_particles: 4,
                }
            }
            _ => MushroomInteraction::Pass,
        }
    }

    pub fn save(&self) -> (&'static str, Option<&[StewEffect]>) {
        (self.variant.serialized_name(), self.stew_effects.as_deref())
    }

    pub fn load(&mut self, kind: Option<&str>, effects: Option<Vec<StewEffect>>) {
        self.variant = kind
            .and_then(MushroomVariant::from_serialized_name)
            .unwrap_or_default();
        self.stew_effects = effects;
    }

    pub fn offspring_variant(
        &self,
        mate: &Self,
        random: &mut impl RandomSource,
    ) -> MushroomVariant {
        if self.variant == mate.variant && random.index(1024) == 0 {
            self.variant.flip()
        } else if random.index(2) == 0 {
            mate.variant
        } else {
            self.variant
        }
    }
}
