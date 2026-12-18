use super::*;
use std::any::Any;
use std::marker::PhantomData;
use std::sync::Arc;

/// The erased form of a component type, suitable for catalog lookup and tooltips.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DataComponentType {
    key: &'static str,
    persistent: bool,
    valued: bool,
}

impl DataComponentType {
    pub const fn key(self) -> &'static str {
        self.key
    }
    pub const fn is_persistent(self) -> bool {
        self.persistent
    }
    pub const fn is_valued(self) -> bool {
        self.valued
    }
}

#[derive(Debug)]
pub struct Valued<T> {
    ty: DataComponentType,
    validate: fn(&T) -> Result<(), ComponentError>,
    marker: PhantomData<fn() -> T>,
}

impl<T> Copy for Valued<T> {}
impl<T> Clone for Valued<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> PartialEq for Valued<T> {
    fn eq(&self, other: &Self) -> bool {
        self.ty == other.ty
    }
}
impl<T> Eq for Valued<T> {}

impl<T> Valued<T> {
    pub const fn component_type(self) -> DataComponentType {
        self.ty
    }
    pub const fn key(self) -> &'static str {
        self.ty.key()
    }
    pub const fn is_persistent(self) -> bool {
        self.ty.is_persistent()
    }
    pub fn validate(self, value: &T) -> Result<(), ComponentError> {
        (self.validate)(value)
    }
}

impl<T> From<Valued<T>> for DataComponentType {
    fn from(value: Valued<T>) -> Self {
        value.ty
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NonValued(DataComponentType);

impl NonValued {
    pub const fn component_type(self) -> DataComponentType {
        self.0
    }
    pub const fn key(self) -> &'static str {
        self.0.key()
    }
    pub const fn is_persistent(self) -> bool {
        self.0.is_persistent()
    }
}

impl From<NonValued> for DataComponentType {
    fn from(value: NonValued) -> Self {
        value.0
    }
}

/// Values stored in an item snapshot, keyed by their catalog descriptor.
#[derive(Clone, Debug, Default)]
pub struct ComponentValues(BTreeMap<DataComponentType, Arc<dyn StoredValue>>);

trait StoredValue: fmt::Debug + Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn same_value(&self, other: &dyn StoredValue) -> bool;
}

impl<T: Any + fmt::Debug + PartialEq + Send + Sync> StoredValue for T {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn same_value(&self, other: &dyn StoredValue) -> bool {
        other.as_any().downcast_ref::<Self>() == Some(self)
    }
}

impl PartialEq for ComponentValues {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self.0.iter().all(|(ty, value)| {
                other
                    .0
                    .get(ty)
                    .is_some_and(|other| value.same_value(other.as_ref()))
            })
    }
}

impl ComponentValues {
    pub fn get<T: 'static>(&self, ty: Valued<T>) -> Option<&T> {
        self.0.get(&ty.ty)?.as_ref().as_any().downcast_ref()
    }

    pub fn has(&self, ty: impl Into<DataComponentType>) -> bool {
        self.0.contains_key(&ty.into())
    }

    pub fn set<T: 'static + fmt::Debug + PartialEq + Send + Sync>(
        &mut self,
        ty: Valued<T>,
        value: T,
    ) -> Result<(), ComponentError> {
        ty.validate(&value)?;
        self.0.insert(ty.ty, Arc::new(value));
        Ok(())
    }

    pub fn set_builder<T: 'static + fmt::Debug + PartialEq + Send + Sync>(
        &mut self,
        ty: Valued<T>,
        builder: impl DataComponentBuilder<T>,
    ) -> Result<(), ComponentError> {
        self.set(ty, builder.build()?)
    }

    pub fn set_marker(&mut self, ty: NonValued) {
        self.0.insert(ty.0, Arc::new(()));
    }

    pub fn remove(&mut self, ty: impl Into<DataComponentType>) -> bool {
        self.0.remove(&ty.into()).is_some()
    }
}

fn always_valid<T>(_: &T) -> Result<(), ComponentError> {
    Ok(())
}
fn positive_int(value: &i32) -> Result<(), ComponentError> {
    check(*value > 0, "value must be positive")
}
fn nonnegative_int(value: &i32) -> Result<(), ComponentError> {
    check(*value >= 0, "value must be nonnegative")
}
fn max_stack(value: &i32) -> Result<(), ComponentError> {
    check((1..=99).contains(value), "stack size must be in 1..=99")
}
fn attack_charge(value: &f32) -> Result<(), ComponentError> {
    check(
        (0.0..=1.0).contains(value),
        "attack charge must be in 0..=1",
    )
}

macro_rules! catalog_entry {
    ($key:literal, $persistent:literal, marker) => {
        NonValued(DataComponentType {
            key: concat!("minecraft:", $key),
            persistent: $persistent,
            valued: false,
        })
    };
    ($key:literal, $persistent:literal, $value:ty, $validate:ident) => {
        Valued {
            ty: DataComponentType {
                key: concat!("minecraft:", $key),
                persistent: $persistent,
                valued: true,
            },
            validate: $validate,
            marker: PhantomData,
        }
    };
}

macro_rules! catalog {
    ($($constant:ident: $descriptor:ty = ($($definition:tt)*);)*) => {
        pub struct DataComponentTypes;

        impl DataComponentTypes {
            $(pub const $constant: $descriptor = catalog_entry!($($definition)*);)*

            pub const ALL: &'static [DataComponentType] = &[$(Self::$constant.component_type(),)*];

            pub fn get(key: &Key) -> Option<DataComponentType> {
                Self::ALL.iter().copied().find(|ty| ty.key() == key.as_str())
            }
        }
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapPostProcessing {
    Lock,
    Scale,
}

macro_rules! registry_values {
    ($($name:ident),* $(,)?) => {$(
        #[derive(Clone, Debug, Eq, PartialEq)]
        pub struct $name(pub Key);
    )*};
}

registry_values!(
    DamageType,
    MusicInstrument,
    TrimMaterial,
    VillagerVariant,
    WolfVariant,
    WolfSoundVariant,
    FoxVariant,
    SalmonSize,
    ParrotVariant,
    TropicalFishPattern,
    MooshroomVariant,
    RabbitVariant,
    PigVariant,
    PigSoundVariant,
    CowVariant,
    CowSoundVariant,
    ChickenVariant,
    ChickenSoundVariant,
    FrogVariant,
    HorseVariant,
    PaintingVariant,
    LlamaVariant,
    AxolotlVariant,
    ZombieNautilusVariant,
    CatVariant,
    CatSoundVariant,
    PotPatternType,
);

catalog! {
    MAX_STACK_SIZE: Valued<i32> = ("max_stack_size", true, i32, max_stack);
    MAX_DAMAGE: Valued<i32> = ("max_damage", true, i32, positive_int);
    DAMAGE: Valued<i32> = ("damage", true, i32, nonnegative_int);
    UNBREAKABLE: NonValued = ("unbreakable", true, marker);
    USE_EFFECTS: Valued<UseEffects> = ("use_effects", true, UseEffects, always_valid);
    CUSTOM_NAME: Valued<Component> = ("custom_name", true, Component, always_valid);
    MINIMUM_ATTACK_CHARGE: Valued<f32> = ("minimum_attack_charge", true, f32, attack_charge);
    DAMAGE_TYPE: Valued<DamageType> = ("damage_type", true, DamageType, always_valid);
    ITEM_NAME: Valued<Component> = ("item_name", true, Component, always_valid);
    ITEM_MODEL: Valued<Key> = ("item_model", true, Key, always_valid);
    LORE: Valued<ItemLore> = ("lore", true, ItemLore, always_valid);
    RARITY: Valued<ItemRarity> = ("rarity", true, ItemRarity, always_valid);
    ENCHANTMENTS: Valued<ItemEnchantments> = ("enchantments", true, ItemEnchantments, always_valid);
    CAN_PLACE_ON: Valued<ItemAdventurePredicate> = ("can_place_on", true, ItemAdventurePredicate, always_valid);
    CAN_BREAK: Valued<ItemAdventurePredicate> = ("can_break", true, ItemAdventurePredicate, always_valid);
    ATTRIBUTE_MODIFIERS: Valued<ItemAttributeModifiers> = ("attribute_modifiers", true, ItemAttributeModifiers, always_valid);
    CUSTOM_MODEL_DATA: Valued<CustomModelData> = ("custom_model_data", true, CustomModelData, always_valid);
    TOOLTIP_DISPLAY: Valued<TooltipDisplay> = ("tooltip_display", true, TooltipDisplay, always_valid);
    REPAIR_COST: Valued<i32> = ("repair_cost", true, i32, nonnegative_int);
    ENCHANTMENT_GLINT_OVERRIDE: Valued<bool> = ("enchantment_glint_override", true, bool, always_valid);
    INTANGIBLE_PROJECTILE: NonValued = ("intangible_projectile", true, marker);
    FOOD: Valued<FoodProperties> = ("food", true, FoodProperties, always_valid);
    CONSUMABLE: Valued<Consumable> = ("consumable", true, Consumable, always_valid);
    USE_REMAINDER: Valued<UseRemainder> = ("use_remainder", true, UseRemainder, always_valid);
    USE_COOLDOWN: Valued<UseCooldown> = ("use_cooldown", true, UseCooldown, always_valid);
    DAMAGE_RESISTANT: Valued<DamageResistant> = ("damage_resistant", true, DamageResistant, always_valid);
    TOOL: Valued<Tool> = ("tool", true, Tool, always_valid);
    WEAPON: Valued<Weapon> = ("weapon", true, Weapon, always_valid);
    ATTACK_RANGE: Valued<AttackRange> = ("attack_range", true, AttackRange, always_valid);
    ENCHANTABLE: Valued<Enchantable> = ("enchantable", true, Enchantable, always_valid);
    EQUIPPABLE: Valued<Equippable> = ("equippable", true, Equippable, always_valid);
    REPAIRABLE: Valued<Repairable> = ("repairable", true, Repairable, always_valid);
    GLIDER: NonValued = ("glider", true, marker);
    TOOLTIP_STYLE: Valued<Key> = ("tooltip_style", true, Key, always_valid);
    DEATH_PROTECTION: Valued<DeathProtection> = ("death_protection", true, DeathProtection, always_valid);
    BLOCKS_ATTACKS: Valued<BlocksAttacks> = ("blocks_attacks", true, BlocksAttacks, always_valid);
    PIERCING_WEAPON: Valued<PiercingWeapon> = ("piercing_weapon", true, PiercingWeapon, always_valid);
    KINETIC_WEAPON: Valued<KineticWeapon> = ("kinetic_weapon", true, KineticWeapon, always_valid);
    ATTACK_ANIMATION: Valued<SwingAnimation> = ("attack_animation", true, SwingAnimation, always_valid);
    INTERACT_ANIMATION: Valued<SwingAnimation> = ("interact_animation", true, SwingAnimation, always_valid);
    VILLAGER_FOOD: Valued<VillagerFood> = ("villager_food", true, VillagerFood, always_valid);
    STORED_ENCHANTMENTS: Valued<ItemEnchantments> = ("stored_enchantments", true, ItemEnchantments, always_valid);
    DYE: Valued<DyeColor> = ("dye", true, DyeColor, always_valid);
    DYED_COLOR: Valued<DyedItemColor> = ("dyed_color", true, DyedItemColor, always_valid);
    MAP_ID: Valued<MapId> = ("map_id", true, MapId, always_valid);
    MAP_DECORATIONS: Valued<MapDecorations> = ("map_decorations", true, MapDecorations, always_valid);
    MAP_POST_PROCESSING: Valued<MapPostProcessing> = ("map_post_processing", false, MapPostProcessing, always_valid);
    CHARGED_PROJECTILES: Valued<ChargedProjectiles> = ("charged_projectiles", true, ChargedProjectiles, always_valid);
    BUNDLE_CONTENTS: Valued<BundleContents> = ("bundle_contents", true, BundleContents, always_valid);
    POTION_CONTENTS: Valued<PotionContents> = ("potion_contents", true, PotionContents, always_valid);
    POTION_DURATION_SCALE: Valued<f32> = ("potion_duration_scale", true, f32, always_valid);
    SUSPICIOUS_STEW_EFFECTS: Valued<SuspiciousStewEffects> = ("suspicious_stew_effects", true, SuspiciousStewEffects, always_valid);
    WRITABLE_BOOK_CONTENT: Valued<WritableBookContent> = ("writable_book_content", true, WritableBookContent, always_valid);
    WRITTEN_BOOK_CONTENT: Valued<WrittenBookContent> = ("written_book_content", true, WrittenBookContent, always_valid);
    TRIM: Valued<ItemArmorTrim> = ("trim", true, ItemArmorTrim, always_valid);
    INSTRUMENT: Valued<MusicInstrument> = ("instrument", true, MusicInstrument, always_valid);
    PROVIDES_TRIM_MATERIAL: Valued<TrimMaterial> = ("provides_trim_material", true, TrimMaterial, always_valid);
    OMINOUS_BOTTLE_AMPLIFIER: Valued<OminousBottleAmplifier> = ("ominous_bottle_amplifier", true, OminousBottleAmplifier, always_valid);
    JUKEBOX_PLAYABLE: Valued<JukeboxPlayable> = ("jukebox_playable", true, JukeboxPlayable, always_valid);
    PROVIDES_BANNER_PATTERNS: Valued<RegistryKeySet> = ("provides_banner_patterns", true, RegistryKeySet, always_valid);
    RECIPES: Valued<Vec<Key>> = ("recipes", true, Vec<Key>, always_valid);
    LODESTONE_TRACKER: Valued<LodestoneTracker> = ("lodestone_tracker", true, LodestoneTracker, always_valid);
    FIREWORK_EXPLOSION: Valued<FireworkEffect> = ("firework_explosion", true, FireworkEffect, always_valid);
    FIREWORKS: Valued<Fireworks> = ("fireworks", true, Fireworks, always_valid);
    PROFILE: Valued<ResolvableProfile> = ("profile", true, ResolvableProfile, always_valid);
    NOTE_BLOCK_SOUND: Valued<Key> = ("note_block_sound", true, Key, always_valid);
    BANNER_PATTERNS: Valued<BannerPatternLayers> = ("banner_patterns", true, BannerPatternLayers, always_valid);
    BASE_COLOR: Valued<DyeColor> = ("base_color", true, DyeColor, always_valid);
    POT_DECORATIONS: Valued<PotDecorations> = ("pot_decorations", true, PotDecorations, always_valid);
    CONTAINER: Valued<ItemContainerContents> = ("container", true, ItemContainerContents, always_valid);
    BLOCK_DATA: Valued<BlockItemDataProperties> = ("block_state", true, BlockItemDataProperties, always_valid);
    SULFUR_CUBE_CONTENT: Valued<SulfurCubeContent> = ("sulfur_cube_content", true, SulfurCubeContent, always_valid);
    CONTAINER_LOOT: Valued<SeededContainerLoot> = ("container_loot", true, SeededContainerLoot, always_valid);
    BREAK_SOUND: Valued<Key> = ("break_sound", true, Key, always_valid);
    MOB_VISIBILITY: Valued<MobVisibility> = ("mob_visibility", true, MobVisibility, always_valid);
    VILLAGER_VARIANT: Valued<VillagerVariant> = ("villager/variant", true, VillagerVariant, always_valid);
    WOLF_VARIANT: Valued<WolfVariant> = ("wolf/variant", true, WolfVariant, always_valid);
    WOLF_SOUND_VARIANT: Valued<WolfSoundVariant> = ("wolf/sound_variant", true, WolfSoundVariant, always_valid);
    WOLF_COLLAR: Valued<DyeColor> = ("wolf/collar", true, DyeColor, always_valid);
    FOX_VARIANT: Valued<FoxVariant> = ("fox/variant", true, FoxVariant, always_valid);
    SALMON_SIZE: Valued<SalmonSize> = ("salmon/size", true, SalmonSize, always_valid);
    PARROT_VARIANT: Valued<ParrotVariant> = ("parrot/variant", true, ParrotVariant, always_valid);
    TROPICAL_FISH_PATTERN: Valued<TropicalFishPattern> = ("tropical_fish/pattern", true, TropicalFishPattern, always_valid);
    TROPICAL_FISH_BASE_COLOR: Valued<DyeColor> = ("tropical_fish/base_color", true, DyeColor, always_valid);
    TROPICAL_FISH_PATTERN_COLOR: Valued<DyeColor> = ("tropical_fish/pattern_color", true, DyeColor, always_valid);
    MOOSHROOM_VARIANT: Valued<MooshroomVariant> = ("mooshroom/variant", true, MooshroomVariant, always_valid);
    RABBIT_VARIANT: Valued<RabbitVariant> = ("rabbit/variant", true, RabbitVariant, always_valid);
    PIG_VARIANT: Valued<PigVariant> = ("pig/variant", true, PigVariant, always_valid);
    PIG_SOUND_VARIANT: Valued<PigSoundVariant> = ("pig/sound_variant", true, PigSoundVariant, always_valid);
    COW_VARIANT: Valued<CowVariant> = ("cow/variant", true, CowVariant, always_valid);
    COW_SOUND_VARIANT: Valued<CowSoundVariant> = ("cow/sound_variant", true, CowSoundVariant, always_valid);
    CHICKEN_VARIANT: Valued<ChickenVariant> = ("chicken/variant", true, ChickenVariant, always_valid);
    CHICKEN_SOUND_VARIANT: Valued<ChickenSoundVariant> = ("chicken/sound_variant", true, ChickenSoundVariant, always_valid);
    FROG_VARIANT: Valued<FrogVariant> = ("frog/variant", true, FrogVariant, always_valid);
    HORSE_VARIANT: Valued<HorseVariant> = ("horse/variant", true, HorseVariant, always_valid);
    PAINTING_VARIANT: Valued<PaintingVariant> = ("painting/variant", true, PaintingVariant, always_valid);
    LLAMA_VARIANT: Valued<LlamaVariant> = ("llama/variant", true, LlamaVariant, always_valid);
    AXOLOTL_VARIANT: Valued<AxolotlVariant> = ("axolotl/variant", true, AxolotlVariant, always_valid);
    ZOMBIE_NAUTILUS_VARIANT: Valued<ZombieNautilusVariant> = ("zombie_nautilus/variant", true, ZombieNautilusVariant, always_valid);
    CAT_VARIANT: Valued<CatVariant> = ("cat/variant", true, CatVariant, always_valid);
    CAT_SOUND_VARIANT: Valued<CatSoundVariant> = ("cat/sound_variant", true, CatSoundVariant, always_valid);
    CAT_COLLAR: Valued<DyeColor> = ("cat/collar", true, DyeColor, always_valid);
    SHEEP_COLOR: Valued<DyeColor> = ("sheep/color", true, DyeColor, always_valid);
    SHULKER_COLOR: Valued<DyeColor> = ("shulker/color", true, DyeColor, always_valid);
    PROVIDES_POTTERY_PATTERN: Valued<PotPatternType> = ("provides_pottery_pattern", true, PotPatternType, always_valid);
    SIGN_TEXT_FRONT: Valued<SignText> = ("sign_text_front", true, SignText, always_valid);
    SIGN_TEXT_BACK: Valued<SignText> = ("sign_text_back", true, SignText, always_valid);
    WAXED: NonValued = ("waxed", true, marker);
    CUSHION_COLOR: Valued<DyeColor> = ("cushion/color", true, DyeColor, always_valid);
}
