//! Built-in visual and sound variant registries, in bootstrap order.

use super::variant::{
    BiomeCheck, HolderSet, ModelAndTexture, MoonBrightnessCheck, PriorityProvider, RegistryEntry,
    ResourceTexture, Selector, SpawnCondition, SpawnContext, SpawnPrioritySelectors,
    StructureCheck,
};

pub struct TemperatureVariants;

impl TemperatureVariants {
    pub const TEMPERATE: &str = "minecraft:temperate";
    pub const WARM: &str = "minecraft:warm";
    pub const COLD: &str = "minecraft:cold";
}

macro_rules! spawn_variant {
    ($variant:ident { $($field:ident: $ty:ty),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $variant {
            $(pub $field: $ty,)+
            pub spawn_conditions: SpawnPrioritySelectors<'static>,
        }

        impl $variant {
            /// Registry synchronization sends the visual fields without spawn selectors.
            pub const fn network_value(self) -> Self {
                Self { spawn_conditions: SpawnPrioritySelectors::EMPTY, ..self }
            }
        }

        impl PriorityProvider<SpawnContext<'_>> for $variant {
            type Condition = SpawnCondition<'static>;

            fn selectors(&self) -> &[Selector<Self::Condition>] {
                self.spawn_conditions.0
            }
        }
    };
}

const fn biome(set: HolderSet<'static>) -> Selector<SpawnCondition<'static>> {
    Selector::new(SpawnCondition::Biome(BiomeCheck(set)), 1)
}

pub mod chicken {
    use super::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum ModelType {
        #[default]
        Normal,
        Cold,
    }
    impl ModelType {
        pub const fn serialized_name(self) -> &'static str {
            match self {
                Self::Normal => "normal",
                Self::Cold => "cold",
            }
        }
    }
    spawn_variant!(ChickenVariant { model_and_texture: ModelAndTexture<ModelType>, baby_asset: ResourceTexture });
    pub const REGISTRY_ID: &str = "minecraft:chicken_variant";
    pub const DEFAULT: &str = TemperatureVariants::TEMPERATE;
    pub static VARIANTS: [RegistryEntry<ChickenVariant>; 3] = [
        RegistryEntry::new(
            TemperatureVariants::TEMPERATE,
            ChickenVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Normal,
                    asset: ResourceTexture("minecraft:entity/chicken/chicken_temperate"),
                },
                baby_asset: ResourceTexture("minecraft:entity/chicken/chicken_temperate_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            TemperatureVariants::WARM,
            ChickenVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Normal,
                    asset: ResourceTexture("minecraft:entity/chicken/chicken_warm"),
                },
                baby_asset: ResourceTexture("minecraft:entity/chicken/chicken_warm_baby"),
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:spawns_warm_variant_farm_animals",
                ))]),
            },
        ),
        RegistryEntry::new(
            TemperatureVariants::COLD,
            ChickenVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Cold,
                    asset: ResourceTexture("minecraft:entity/chicken/chicken_cold"),
                },
                baby_asset: ResourceTexture("minecraft:entity/chicken/chicken_cold_baby"),
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:spawns_cold_variant_farm_animals",
                ))]),
            },
        ),
    ];
    pub const SOUND_REGISTRY_ID: &str = "minecraft:chicken_sound_variant";
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ChickenSoundSet {
        pub ambient_sound: &'static str,
        pub hurt_sound: &'static str,
        pub death_sound: &'static str,
        pub step_sound: &'static str,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ChickenSoundVariant {
        pub adult_sounds: ChickenSoundSet,
        pub baby_sounds: ChickenSoundSet,
    }
    impl ChickenSoundVariant {
        pub const fn for_age(&self, baby: bool) -> &ChickenSoundSet {
            if baby {
                &self.baby_sounds
            } else {
                &self.adult_sounds
            }
        }
    }
    const BABY_SOUNDS: ChickenSoundSet = ChickenSoundSet {
        ambient_sound: "minecraft:entity.baby_chicken.ambient",
        hurt_sound: "minecraft:entity.baby_chicken.hurt",
        death_sound: "minecraft:entity.baby_chicken.death",
        step_sound: "minecraft:entity.baby_chicken.step",
    };
    pub static SOUND_VARIANTS: [RegistryEntry<ChickenSoundVariant>; 2] = [
        RegistryEntry::new(
            "minecraft:classic",
            ChickenSoundVariant {
                adult_sounds: ChickenSoundSet {
                    ambient_sound: "minecraft:entity.chicken.ambient",
                    hurt_sound: "minecraft:entity.chicken.hurt",
                    death_sound: "minecraft:entity.chicken.death",
                    step_sound: "minecraft:entity.chicken.step",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:picky",
            ChickenSoundVariant {
                adult_sounds: ChickenSoundSet {
                    ambient_sound: "minecraft:entity.chicken_picky.ambient",
                    hurt_sound: "minecraft:entity.chicken_picky.hurt",
                    death_sound: "minecraft:entity.chicken_picky.death",
                    step_sound: "minecraft:entity.chicken.step",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
    ];
}

pub mod cow {
    use super::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum ModelType {
        #[default]
        Normal,
        Cold,
        Warm,
    }
    impl ModelType {
        pub const fn serialized_name(self) -> &'static str {
            match self {
                Self::Normal => "normal",
                Self::Cold => "cold",
                Self::Warm => "warm",
            }
        }
    }
    spawn_variant!(CowVariant { model_and_texture: ModelAndTexture<ModelType>, baby_asset: ResourceTexture });
    pub const REGISTRY_ID: &str = "minecraft:cow_variant";
    pub const DEFAULT: &str = TemperatureVariants::TEMPERATE;
    pub static VARIANTS: [RegistryEntry<CowVariant>; 3] = [
        RegistryEntry::new(
            TemperatureVariants::TEMPERATE,
            CowVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Normal,
                    asset: ResourceTexture("minecraft:entity/cow/cow_temperate"),
                },
                baby_asset: ResourceTexture("minecraft:entity/cow/cow_temperate_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            TemperatureVariants::WARM,
            CowVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Warm,
                    asset: ResourceTexture("minecraft:entity/cow/cow_warm"),
                },
                baby_asset: ResourceTexture("minecraft:entity/cow/cow_warm_baby"),
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:spawns_warm_variant_farm_animals",
                ))]),
            },
        ),
        RegistryEntry::new(
            TemperatureVariants::COLD,
            CowVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Cold,
                    asset: ResourceTexture("minecraft:entity/cow/cow_cold"),
                },
                baby_asset: ResourceTexture("minecraft:entity/cow/cow_cold_baby"),
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:spawns_cold_variant_farm_animals",
                ))]),
            },
        ),
    ];
    pub const SOUND_REGISTRY_ID: &str = "minecraft:cow_sound_variant";
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CowSoundVariant {
        pub ambient_sound: &'static str,
        pub hurt_sound: &'static str,
        pub death_sound: &'static str,
        pub step_sound: &'static str,
    }
    pub static SOUND_VARIANTS: [RegistryEntry<CowSoundVariant>; 2] = [
        RegistryEntry::new(
            "minecraft:classic",
            CowSoundVariant {
                ambient_sound: "minecraft:entity.cow.ambient",
                hurt_sound: "minecraft:entity.cow.hurt",
                death_sound: "minecraft:entity.cow.death",
                step_sound: "minecraft:entity.cow.step",
            },
        ),
        RegistryEntry::new(
            "minecraft:moody",
            CowSoundVariant {
                ambient_sound: "minecraft:entity.cow_moody.ambient",
                hurt_sound: "minecraft:entity.cow_moody.hurt",
                death_sound: "minecraft:entity.cow_moody.death",
                step_sound: "minecraft:entity.cow_moody.step",
            },
        ),
    ];
}

pub mod feline {
    use super::*;
    spawn_variant!(CatVariant {
        asset: ResourceTexture,
        baby_asset: ResourceTexture
    });
    pub const REGISTRY_ID: &str = "minecraft:cat_variant";
    pub static VARIANTS: [RegistryEntry<CatVariant>; 11] = [
        RegistryEntry::new(
            "minecraft:tabby",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_tabby"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_tabby_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:black",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_black"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_black_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:red",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_red"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_red_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:siamese",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_siamese"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_siamese_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:british_shorthair",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_british_shorthair"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_british_shorthair_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:calico",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_calico"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_calico_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:persian",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_persian"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_persian_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:ragdoll",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_ragdoll"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_ragdoll_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:white",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_white"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_white_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:jellie",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_jellie"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_jellie_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:all_black",
            CatVariant {
                asset: ResourceTexture("minecraft:entity/cat/cat_all_black"),
                baby_asset: ResourceTexture("minecraft:entity/cat/cat_all_black_baby"),
                spawn_conditions: SpawnPrioritySelectors(&[
                    Selector::new(
                        SpawnCondition::Structure(StructureCheck(HolderSet::Tag(
                            "minecraft:cats_spawn_as_black",
                        ))),
                        1,
                    ),
                    Selector::new(
                        SpawnCondition::MoonBrightness(MoonBrightnessCheck::at_least(0.9)),
                        0,
                    ),
                ]),
            },
        ),
    ];
    pub const SOUND_REGISTRY_ID: &str = "minecraft:cat_sound_variant";
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CatSoundSet {
        pub ambient_sound: &'static str,
        pub stray_ambient_sound: &'static str,
        pub hiss_sound: &'static str,
        pub hurt_sound: &'static str,
        pub death_sound: &'static str,
        pub eat_sound: &'static str,
        pub beg_for_food_sound: &'static str,
        pub purr_sound: &'static str,
        pub purreow_sound: &'static str,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CatSoundVariant {
        pub adult_sounds: CatSoundSet,
        pub baby_sounds: CatSoundSet,
    }
    impl CatSoundVariant {
        pub const fn for_age(&self, baby: bool) -> &CatSoundSet {
            if baby {
                &self.baby_sounds
            } else {
                &self.adult_sounds
            }
        }
    }
    const BABY_SOUNDS: CatSoundSet = CatSoundSet {
        ambient_sound: "minecraft:entity.baby_cat.ambient",
        stray_ambient_sound: "minecraft:entity.baby_cat.stray_ambient",
        hiss_sound: "minecraft:entity.baby_cat.hiss",
        hurt_sound: "minecraft:entity.baby_cat.hurt",
        death_sound: "minecraft:entity.baby_cat.death",
        eat_sound: "minecraft:entity.baby_cat.eat",
        beg_for_food_sound: "minecraft:entity.baby_cat.beg_for_food",
        purr_sound: "minecraft:entity.baby_cat.purr",
        purreow_sound: "minecraft:entity.baby_cat.purreow",
    };
    pub static SOUND_VARIANTS: [RegistryEntry<CatSoundVariant>; 2] = [
        RegistryEntry::new(
            "minecraft:classic",
            CatSoundVariant {
                adult_sounds: CatSoundSet {
                    ambient_sound: "minecraft:entity.cat.ambient",
                    stray_ambient_sound: "minecraft:entity.cat.stray_ambient",
                    hiss_sound: "minecraft:entity.cat.hiss",
                    hurt_sound: "minecraft:entity.cat.hurt",
                    death_sound: "minecraft:entity.cat.death",
                    eat_sound: "minecraft:entity.cat.eat",
                    beg_for_food_sound: "minecraft:entity.cat.beg_for_food",
                    purr_sound: "minecraft:entity.cat.purr",
                    purreow_sound: "minecraft:entity.cat.purreow",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:royal",
            CatSoundVariant {
                adult_sounds: CatSoundSet {
                    ambient_sound: "minecraft:entity.cat_royal.ambient",
                    stray_ambient_sound: "minecraft:entity.cat_royal.stray_ambient",
                    hiss_sound: "minecraft:entity.cat_royal.hiss",
                    hurt_sound: "minecraft:entity.cat_royal.hurt",
                    death_sound: "minecraft:entity.cat_royal.death",
                    eat_sound: "minecraft:entity.cat_royal.eat",
                    beg_for_food_sound: "minecraft:entity.cat_royal.beg_for_food",
                    purr_sound: "minecraft:entity.cat_royal.purr",
                    purreow_sound: "minecraft:entity.cat_royal.purreow",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
    ];
}

pub mod frog {
    use super::*;
    spawn_variant!(FrogVariant {
        asset: ResourceTexture
    });
    pub const REGISTRY_ID: &str = "minecraft:frog_variant";
    pub static VARIANTS: [RegistryEntry<FrogVariant>; 3] = [
        RegistryEntry::new(
            TemperatureVariants::TEMPERATE,
            FrogVariant {
                asset: ResourceTexture("minecraft:entity/frog/frog_temperate"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            TemperatureVariants::WARM,
            FrogVariant {
                asset: ResourceTexture("minecraft:entity/frog/frog_warm"),
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:spawns_warm_variant_frogs",
                ))]),
            },
        ),
        RegistryEntry::new(
            TemperatureVariants::COLD,
            FrogVariant {
                asset: ResourceTexture("minecraft:entity/frog/frog_cold"),
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:spawns_cold_variant_frogs",
                ))]),
            },
        ),
    ];
}

pub mod nautilus {
    use super::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum ModelType {
        #[default]
        Normal,
        Warm,
    }
    impl ModelType {
        pub const fn serialized_name(self) -> &'static str {
            match self {
                Self::Normal => "normal",
                Self::Warm => "warm",
            }
        }
    }
    spawn_variant!(ZombieNautilusVariant { model_and_texture: ModelAndTexture<ModelType> });
    pub const REGISTRY_ID: &str = "minecraft:zombie_nautilus_variant";
    pub const DEFAULT: &str = TemperatureVariants::TEMPERATE;
    pub static VARIANTS: [RegistryEntry<ZombieNautilusVariant>; 2] = [
        RegistryEntry::new(
            TemperatureVariants::TEMPERATE,
            ZombieNautilusVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Normal,
                    asset: ResourceTexture("minecraft:entity/nautilus/zombie_nautilus"),
                },
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            TemperatureVariants::WARM,
            ZombieNautilusVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Warm,
                    asset: ResourceTexture("minecraft:entity/nautilus/zombie_nautilus_coral"),
                },
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:spawns_coral_variant_zombie_nautilus",
                ))]),
            },
        ),
    ];
}

pub mod pig {
    use super::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum ModelType {
        #[default]
        Normal,
        Cold,
    }
    impl ModelType {
        pub const fn serialized_name(self) -> &'static str {
            match self {
                Self::Normal => "normal",
                Self::Cold => "cold",
            }
        }
    }
    spawn_variant!(PigVariant { model_and_texture: ModelAndTexture<ModelType>, baby_asset: ResourceTexture });
    pub const REGISTRY_ID: &str = "minecraft:pig_variant";
    pub const DEFAULT: &str = TemperatureVariants::TEMPERATE;
    pub static VARIANTS: [RegistryEntry<PigVariant>; 3] = [
        RegistryEntry::new(
            TemperatureVariants::TEMPERATE,
            PigVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Normal,
                    asset: ResourceTexture("minecraft:entity/pig/pig_temperate"),
                },
                baby_asset: ResourceTexture("minecraft:entity/pig/pig_temperate_baby"),
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            TemperatureVariants::WARM,
            PigVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Normal,
                    asset: ResourceTexture("minecraft:entity/pig/pig_warm"),
                },
                baby_asset: ResourceTexture("minecraft:entity/pig/pig_warm_baby"),
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:spawns_warm_variant_farm_animals",
                ))]),
            },
        ),
        RegistryEntry::new(
            TemperatureVariants::COLD,
            PigVariant {
                model_and_texture: ModelAndTexture {
                    model: ModelType::Cold,
                    asset: ResourceTexture("minecraft:entity/pig/pig_cold"),
                },
                baby_asset: ResourceTexture("minecraft:entity/pig/pig_cold_baby"),
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:spawns_cold_variant_farm_animals",
                ))]),
            },
        ),
    ];
    pub const SOUND_REGISTRY_ID: &str = "minecraft:pig_sound_variant";
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct PigSoundSet {
        pub ambient_sound: &'static str,
        pub hurt_sound: &'static str,
        pub death_sound: &'static str,
        pub step_sound: &'static str,
        pub eat_sound: &'static str,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct PigSoundVariant {
        pub adult_sounds: PigSoundSet,
        pub baby_sounds: PigSoundSet,
    }
    impl PigSoundVariant {
        pub const fn for_age(&self, baby: bool) -> &PigSoundSet {
            if baby {
                &self.baby_sounds
            } else {
                &self.adult_sounds
            }
        }
    }
    const BABY_SOUNDS: PigSoundSet = PigSoundSet {
        ambient_sound: "minecraft:entity.baby_pig.ambient",
        hurt_sound: "minecraft:entity.baby_pig.hurt",
        death_sound: "minecraft:entity.baby_pig.death",
        step_sound: "minecraft:entity.baby_pig.step",
        eat_sound: "minecraft:entity.baby_pig.eat",
    };
    pub static SOUND_VARIANTS: [RegistryEntry<PigSoundVariant>; 3] = [
        RegistryEntry::new(
            "minecraft:classic",
            PigSoundVariant {
                adult_sounds: PigSoundSet {
                    ambient_sound: "minecraft:entity.pig.ambient",
                    hurt_sound: "minecraft:entity.pig.hurt",
                    death_sound: "minecraft:entity.pig.death",
                    step_sound: "minecraft:entity.pig.step",
                    eat_sound: "minecraft:entity.pig.eat",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:big",
            PigSoundVariant {
                adult_sounds: PigSoundSet {
                    ambient_sound: "minecraft:entity.pig_big.ambient",
                    hurt_sound: "minecraft:entity.pig_big.hurt",
                    death_sound: "minecraft:entity.pig_big.death",
                    step_sound: "minecraft:entity.pig.step",
                    eat_sound: "minecraft:entity.pig_big.eat",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:mini",
            PigSoundVariant {
                adult_sounds: PigSoundSet {
                    ambient_sound: "minecraft:entity.pig_mini.ambient",
                    hurt_sound: "minecraft:entity.pig_mini.hurt",
                    death_sound: "minecraft:entity.pig_mini.death",
                    step_sound: "minecraft:entity.pig.step",
                    eat_sound: "minecraft:entity.pig_mini.eat",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
    ];
}

pub mod wolf {
    use super::*;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct AssetInfo {
        pub wild: ResourceTexture,
        pub tame: ResourceTexture,
        pub angry: ResourceTexture,
    }
    spawn_variant!(WolfVariant {
        assets: AssetInfo,
        baby_assets: AssetInfo
    });
    pub const REGISTRY_ID: &str = "minecraft:wolf_variant";
    pub const DEFAULT: &str = "minecraft:pale";
    pub static VARIANTS: [RegistryEntry<WolfVariant>; 9] = [
        RegistryEntry::new(
            "minecraft:pale",
            WolfVariant {
                assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_tame"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_angry"),
                },
                baby_assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_baby"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_tame_baby"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_angry_baby"),
                },
                spawn_conditions: SpawnPrioritySelectors::FALLBACK,
            },
        ),
        RegistryEntry::new(
            "minecraft:spotted",
            WolfVariant {
                assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_spotted"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_spotted_tame"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_spotted_angry"),
                },
                baby_assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_spotted_baby"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_spotted_tame_baby"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_spotted_angry_baby"),
                },
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:is_savanna",
                ))]),
            },
        ),
        RegistryEntry::new(
            "minecraft:snowy",
            WolfVariant {
                assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_snowy"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_snowy_tame"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_snowy_angry"),
                },
                baby_assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_snowy_baby"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_snowy_tame_baby"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_snowy_angry_baby"),
                },
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Direct(&[
                    "minecraft:grove",
                ]))]),
            },
        ),
        RegistryEntry::new(
            "minecraft:black",
            WolfVariant {
                assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_black"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_black_tame"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_black_angry"),
                },
                baby_assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_black_baby"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_black_tame_baby"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_black_angry_baby"),
                },
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Direct(&[
                    "minecraft:old_growth_pine_taiga",
                ]))]),
            },
        ),
        RegistryEntry::new(
            "minecraft:ashen",
            WolfVariant {
                assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_ashen"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_ashen_tame"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_ashen_angry"),
                },
                baby_assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_ashen_baby"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_ashen_tame_baby"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_ashen_angry_baby"),
                },
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Direct(&[
                    "minecraft:snowy_taiga",
                ]))]),
            },
        ),
        RegistryEntry::new(
            "minecraft:rusty",
            WolfVariant {
                assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_rusty"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_rusty_tame"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_rusty_angry"),
                },
                baby_assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_rusty_baby"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_rusty_tame_baby"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_rusty_angry_baby"),
                },
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:is_jungle",
                ))]),
            },
        ),
        RegistryEntry::new(
            "minecraft:woods",
            WolfVariant {
                assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_woods"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_woods_tame"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_woods_angry"),
                },
                baby_assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_woods_baby"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_woods_tame_baby"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_woods_angry_baby"),
                },
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Direct(&[
                    "minecraft:forest",
                ]))]),
            },
        ),
        RegistryEntry::new(
            "minecraft:chestnut",
            WolfVariant {
                assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_chestnut"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_chestnut_tame"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_chestnut_angry"),
                },
                baby_assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_chestnut_baby"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_chestnut_tame_baby"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_chestnut_angry_baby"),
                },
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Direct(&[
                    "minecraft:old_growth_spruce_taiga",
                ]))]),
            },
        ),
        RegistryEntry::new(
            "minecraft:striped",
            WolfVariant {
                assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_striped"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_striped_tame"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_striped_angry"),
                },
                baby_assets: AssetInfo {
                    wild: ResourceTexture("minecraft:entity/wolf/wolf_striped_baby"),
                    tame: ResourceTexture("minecraft:entity/wolf/wolf_striped_tame_baby"),
                    angry: ResourceTexture("minecraft:entity/wolf/wolf_striped_angry_baby"),
                },
                spawn_conditions: SpawnPrioritySelectors(&[biome(HolderSet::Tag(
                    "minecraft:is_badlands",
                ))]),
            },
        ),
    ];
    pub const SOUND_REGISTRY_ID: &str = "minecraft:wolf_sound_variant";
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WolfSoundSet {
        pub ambient_sound: &'static str,
        pub death_sound: &'static str,
        pub growl_sound: &'static str,
        pub hurt_sound: &'static str,
        pub pant_sound: &'static str,
        pub whine_sound: &'static str,
        pub step_sound: &'static str,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct WolfSoundVariant {
        pub adult_sounds: WolfSoundSet,
        pub baby_sounds: WolfSoundSet,
    }
    impl WolfSoundVariant {
        pub const fn for_age(&self, baby: bool) -> &WolfSoundSet {
            if baby {
                &self.baby_sounds
            } else {
                &self.adult_sounds
            }
        }
    }
    const BABY_SOUNDS: WolfSoundSet = WolfSoundSet {
        ambient_sound: "minecraft:entity.baby_wolf.ambient",
        death_sound: "minecraft:entity.baby_wolf.death",
        growl_sound: "minecraft:entity.baby_wolf.growl",
        hurt_sound: "minecraft:entity.baby_wolf.hurt",
        pant_sound: "minecraft:entity.baby_wolf.pant",
        whine_sound: "minecraft:entity.baby_wolf.whine",
        step_sound: "minecraft:entity.baby_wolf.step",
    };
    pub static SOUND_VARIANTS: [RegistryEntry<WolfSoundVariant>; 7] = [
        RegistryEntry::new(
            "minecraft:classic",
            WolfSoundVariant {
                adult_sounds: WolfSoundSet {
                    ambient_sound: "minecraft:entity.wolf.ambient",
                    death_sound: "minecraft:entity.wolf.death",
                    growl_sound: "minecraft:entity.wolf.growl",
                    hurt_sound: "minecraft:entity.wolf.hurt",
                    pant_sound: "minecraft:entity.wolf.pant",
                    whine_sound: "minecraft:entity.wolf.whine",
                    step_sound: "minecraft:entity.wolf.step",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:puglin",
            WolfSoundVariant {
                adult_sounds: WolfSoundSet {
                    ambient_sound: "minecraft:entity.wolf_puglin.ambient",
                    death_sound: "minecraft:entity.wolf_puglin.death",
                    growl_sound: "minecraft:entity.wolf_puglin.growl",
                    hurt_sound: "minecraft:entity.wolf_puglin.hurt",
                    pant_sound: "minecraft:entity.wolf_puglin.pant",
                    whine_sound: "minecraft:entity.wolf_puglin.whine",
                    step_sound: "minecraft:entity.wolf.step",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:sad",
            WolfSoundVariant {
                adult_sounds: WolfSoundSet {
                    ambient_sound: "minecraft:entity.wolf_sad.ambient",
                    death_sound: "minecraft:entity.wolf_sad.death",
                    growl_sound: "minecraft:entity.wolf_sad.growl",
                    hurt_sound: "minecraft:entity.wolf_sad.hurt",
                    pant_sound: "minecraft:entity.wolf_sad.pant",
                    whine_sound: "minecraft:entity.wolf_sad.whine",
                    step_sound: "minecraft:entity.wolf.step",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:angry",
            WolfSoundVariant {
                adult_sounds: WolfSoundSet {
                    ambient_sound: "minecraft:entity.wolf_angry.ambient",
                    death_sound: "minecraft:entity.wolf_angry.death",
                    growl_sound: "minecraft:entity.wolf_angry.growl",
                    hurt_sound: "minecraft:entity.wolf_angry.hurt",
                    pant_sound: "minecraft:entity.wolf_angry.pant",
                    whine_sound: "minecraft:entity.wolf_angry.whine",
                    step_sound: "minecraft:entity.wolf.step",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:grumpy",
            WolfSoundVariant {
                adult_sounds: WolfSoundSet {
                    ambient_sound: "minecraft:entity.wolf_grumpy.ambient",
                    death_sound: "minecraft:entity.wolf_grumpy.death",
                    growl_sound: "minecraft:entity.wolf_grumpy.growl",
                    hurt_sound: "minecraft:entity.wolf_grumpy.hurt",
                    pant_sound: "minecraft:entity.wolf_grumpy.pant",
                    whine_sound: "minecraft:entity.wolf_grumpy.whine",
                    step_sound: "minecraft:entity.wolf.step",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:big",
            WolfSoundVariant {
                adult_sounds: WolfSoundSet {
                    ambient_sound: "minecraft:entity.wolf_big.ambient",
                    death_sound: "minecraft:entity.wolf_big.death",
                    growl_sound: "minecraft:entity.wolf_big.growl",
                    hurt_sound: "minecraft:entity.wolf_big.hurt",
                    pant_sound: "minecraft:entity.wolf_big.pant",
                    whine_sound: "minecraft:entity.wolf_big.whine",
                    step_sound: "minecraft:entity.wolf.step",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
        RegistryEntry::new(
            "minecraft:cute",
            WolfSoundVariant {
                adult_sounds: WolfSoundSet {
                    ambient_sound: "minecraft:entity.wolf_cute.ambient",
                    death_sound: "minecraft:entity.wolf_cute.death",
                    growl_sound: "minecraft:entity.wolf_cute.growl",
                    hurt_sound: "minecraft:entity.wolf_cute.hurt",
                    pant_sound: "minecraft:entity.wolf_cute.pant",
                    whine_sound: "minecraft:entity.wolf_cute.whine",
                    step_sound: "minecraft:entity.wolf.step",
                },
                baby_sounds: BABY_SOUNDS,
            },
        ),
    ];
}
