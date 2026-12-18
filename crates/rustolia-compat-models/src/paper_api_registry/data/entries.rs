use super::super::{
    Key, Registry, RegistryKeySet, Result, TypedKey, check_registry, registries, types,
};
use super::{
    ClientTextureAsset, Component, RegistryBuilder, RegistryBuilderFactory, RegistryHolder, inline,
    nonnegative, positive, range, validate,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DamageScaling {
    Never,
    WhenCausedByLivingNonPlayer,
    Always,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DamageEffect {
    Hurt,
    Thorns,
    Drowning,
    Burning,
    Poking,
    Freezing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeathMessageType {
    Default,
    FallVariants,
    IntentionalGameDesign,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EquipmentSlotGroup {
    Any,
    MainHand,
    OffHand,
    Hand,
    Feet,
    Legs,
    Chest,
    Head,
    Armor,
    Body,
    Saddle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EnchantmentCost {
    pub base_cost: i32,
    pub additional_per_level_cost: i32,
}

impl EnchantmentCost {
    pub const fn of(base_cost: i32, additional_per_level_cost: i32) -> Self {
        Self {
            base_cost,
            additional_per_level_cost,
        }
    }
}

fn nonnegative_int(value: &i32, field: &'static str) -> Result<()> {
    validate(*value >= 0, field)
}

fn item_set(set: &RegistryKeySet<types::ItemType>, _: &'static str) -> Result<()> {
    check_registry(registries::ITEM.key(), set.registry_key().key())
}

entry!(GameEventRegistryEntry, GameEventBuilder {
    required { range: i32 => set_range, nonnegative_int; }
    defaults {}
});

entry!(DamageTypeRegistryEntry, DamageTypeBuilder {
    required {
        message_id: String => set_message_id;
        damage_scaling: DamageScaling => set_damage_scaling;
        exhaustion: f32 => set_exhaustion;
    }
    defaults {
        damage_effect: DamageEffect = DamageEffect::Hurt => set_damage_effect;
        death_message_type: DeathMessageType = DeathMessageType::Default => set_death_message_type;
    }
});

entry!(EnchantmentRegistryEntry, EnchantmentBuilder {
    required {
        description: Component => set_description;
        supported_items: RegistryKeySet<types::ItemType> => set_supported_items, item_set;
        weight: i32 => set_weight, |value: &i32, field| range(*value, 1, 1024, field);
        max_level: i32 => set_max_level, |value: &i32, field| range(*value, 1, 255, field);
        minimum_cost: EnchantmentCost => set_minimum_cost;
        maximum_cost: EnchantmentCost => set_maximum_cost;
        anvil_cost: i32 => set_anvil_cost, nonnegative_int;
        active_slots: Vec<EquipmentSlotGroup> => set_active_slots;
    }
    defaults {
        primary_items: Option<RegistryKeySet<types::ItemType>> = None => set_primary_items,
            |value: &Option<RegistryKeySet<types::ItemType>>, field| {
                value.as_ref().map_or(Ok(()), |set| item_set(set, field))
            };
        exclusive_with: RegistryKeySet<EnchantmentRegistryEntry> =
            RegistryKeySet::new(registries::ENCHANTMENT, []) => set_exclusive_with,
            |value: &RegistryKeySet<EnchantmentRegistryEntry>, _| {
                check_registry(registries::ENCHANTMENT.key(), value.registry_key().key())
            };
    }
});

entry!(BannerPatternRegistryEntry, BannerPatternBuilder {
    required { asset_id: Key => set_asset_id; translation_key: String => set_translation_key; }
    defaults {}
});

entry!(DecoratedPotPatternRegistryEntry, DecoratedPotPatternBuilder {
    required { asset_id: Key => set_asset_id; }
    defaults {}
});

entry!(PaintingVariantRegistryEntry, PaintingVariantBuilder {
    required {
        width: i32 => set_width, |value: &i32, field| range(*value, 1, 16, field);
        height: i32 => set_height, |value: &i32, field| range(*value, 1, 16, field);
        asset_id: Key => set_asset_id;
    }
    defaults {
        title: Option<Component> = None => set_title;
        author: Option<Component> = None => set_author;
    }
});

entry!(SoundEventRegistryEntry, SoundEventBuilder {
    required { location: Key => set_location; }
    defaults { fixed_range: Option<f32> = None => set_fixed_range; }
});

type SoundHolder = RegistryHolder<types::SoundEvent, SoundEventRegistryEntry>;

fn sound_holder(value: &SoundHolder, _: &'static str) -> Result<()> {
    if let RegistryHolder::Reference(key) = value {
        check_registry(registries::SOUND_EVENT.key(), key.registry_key().key())?;
    }
    Ok(())
}

entry!(InstrumentRegistryEntry, InstrumentBuilder {
    required {
        sound_event: SoundHolder => set_sound_event, sound_holder;
        duration: f32 => set_duration, |value: &f32, field| nonnegative(*value, field);
        range: f32 => set_range, |value: &f32, field| positive(*value, field);
        description: Component => set_description;
    }
    defaults { durability_damage: i32 = 0 => set_durability_damage, nonnegative_int; }
});

entry!(JukeboxSongRegistryEntry, JukeboxSongBuilder {
    required {
        sound_event: SoundHolder => set_sound_event, sound_holder;
        description: Component => set_description;
        length_in_seconds: f32 => set_length_in_seconds, |value: &f32, field| positive(*value, field);
        comparator_output: i32 => set_comparator_output, |value: &i32, field| range(*value, 0, 15, field);
    }
    defaults {}
});

macro_rules! sound_overloads {
    ($($builder:ident),*) => {$(
        impl $builder {
            pub fn set_sound_event_key(&mut self, key: TypedKey<types::SoundEvent>) -> Result<&mut Self> {
                self.set_sound_event(RegistryHolder::Reference(key))
            }

            pub fn set_inline_sound_event(
                &mut self,
                registry: Option<&Registry<SoundEventRegistryEntry>>,
                configure: impl FnOnce(&mut RegistryBuilderFactory<'_, SoundEventRegistryEntry, SoundEventBuilder>) -> Result<()>,
            ) -> Result<&mut Self> {
                let sound = inline(registries::SOUND_EVENT, registry, configure)?;
                self.set_sound_event(RegistryHolder::Inlined(sound))
            }
        }
    )*};
}

sound_overloads!(InstrumentBuilder, JukeboxSongBuilder);

entry!(TrimMaterialRegistryEntry, TrimMaterialBuilder {
    required { palette_id: Key => set_palette_id; description: Component => set_description; }
    defaults {}
});

entry!(TrimPatternRegistryEntry, TrimPatternBuilder {
    required { asset_id: Key => set_asset_id; description: Component => set_description; }
    defaults { decal: bool = false => set_decal; }
});

entry!(CatTypeRegistryEntry, CatTypeBuilder {
    required {
        client_texture_asset: ClientTextureAsset => set_client_texture_asset;
        baby_client_texture_asset: ClientTextureAsset => set_baby_client_texture_asset;
    }
    defaults {}
});

entry!(FrogVariantRegistryEntry, FrogVariantBuilder {
    required { client_texture_asset: ClientTextureAsset => set_client_texture_asset; }
    defaults {}
});

macro_rules! variant {
    ($entry:ident, $builder:ident, $model:ident { $($kind:ident),+ }; $($field:ident => $set:ident),+) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum $model { $($kind),+ }

        entry!($entry, $builder {
            required {
                $($field: ClientTextureAsset => $set;)*
                model: $model => set_model;
            }
            defaults {}
        });
    };
}

variant!(ChickenVariantRegistryEntry, ChickenVariantBuilder, ChickenModel { Normal, Cold };
    client_texture_asset => set_client_texture_asset, baby_client_texture_asset => set_baby_client_texture_asset);
variant!(CowVariantRegistryEntry, CowVariantBuilder, CowModel { Normal, Cold, Warm };
    client_texture_asset => set_client_texture_asset, baby_client_texture_asset => set_baby_client_texture_asset);
variant!(PigVariantRegistryEntry, PigVariantBuilder, PigModel { Normal, Cold };
    client_texture_asset => set_client_texture_asset, baby_client_texture_asset => set_baby_client_texture_asset);
variant!(ZombieNautilusVariantRegistryEntry, ZombieNautilusVariantBuilder, ZombieNautilusModel { Normal, Warm };
    client_texture_asset => set_client_texture_asset);

entry!(WolfVariantRegistryEntry, WolfVariantBuilder {
    required {
        angry_client_texture_asset: ClientTextureAsset => set_angry_client_texture_asset;
        wild_client_texture_asset: ClientTextureAsset => set_wild_client_texture_asset;
        tame_client_texture_asset: ClientTextureAsset => set_tame_client_texture_asset;
        baby_angry_client_texture_asset: ClientTextureAsset => set_baby_angry_client_texture_asset;
        baby_wild_client_texture_asset: ClientTextureAsset => set_baby_wild_client_texture_asset;
        baby_tame_client_texture_asset: ClientTextureAsset => set_baby_tame_client_texture_asset;
    }
    defaults {}
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorldClockRegistryEntry;

impl WorldClockRegistryEntry {
    pub fn builder() -> WorldClockBuilder {
        WorldClockBuilder
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorldClockBuilder;

impl RegistryBuilder<WorldClockRegistryEntry> for WorldClockBuilder {
    fn from_entry(_: &WorldClockRegistryEntry) -> Self {
        Self
    }

    fn build(self) -> Result<WorldClockRegistryEntry> {
        Ok(WorldClockRegistryEntry)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimeMarker {
    ticks: i32,
    pub show_in_commands: bool,
}

impl TimeMarker {
    pub fn of(ticks: i32, show_in_commands: bool) -> Result<Self> {
        nonnegative_int(&ticks, "ticks")?;
        Ok(Self {
            ticks,
            show_in_commands,
        })
    }

    pub const fn ticks(&self) -> i32 {
        self.ticks
    }
}

entry!(TimelineRegistryEntry, TimelineBuilder {
    required {
        clock: TypedKey<types::WorldClock> => set_clock, |value: &TypedKey<types::WorldClock>, _| {
            check_registry(registries::WORLD_CLOCK.key(), value.registry_key().key())
        };
    }
    defaults {
        period_ticks: Option<i32> = None => set_period,
            |value: &Option<i32>, field| value.map_or(Ok(()), |ticks| validate(ticks > 0, field));
        time_markers: BTreeMap<Key, TimeMarker> = BTreeMap::new() => set_time_markers;
    }
});

impl TimelineBuilder {
    pub fn set_period_ticks(&mut self, ticks: i32) -> Result<&mut Self> {
        self.set_period(Some(ticks))
    }

    pub fn clear_period_ticks(&mut self) -> &mut Self {
        self.period_ticks = None;
        self
    }

    pub fn add_time_marker(
        &mut self,
        key: Key,
        ticks: i32,
        show_in_commands: bool,
    ) -> Result<&mut Self> {
        self.time_markers
            .insert(key, TimeMarker::of(ticks, show_in_commands)?);
        Ok(self)
    }
}
