/// Registry value types. Registries with builder contracts use their entry data
/// directly. Other registry value types are keyed stand-ins for host API objects.
pub mod types {
    use super::Key;
    macro_rules! keyed_values {
        ($($name:ident),* $(,)?) => {$(
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct $name(pub Key);
        )*};
    }
    keyed_values!(
        StructureType,
        MobEffect,
        BlockType,
        ItemType,
        VillagerProfession,
        PoiType,
        VillagerType,
        MapDecorationType,
        MenuType,
        Attribute,
        Fluid,
        DataComponentType,
        GameRule,
        Biome,
        Structure,
        WolfSoundVariant,
        CatSoundVariant,
        ChickenSoundVariant,
        CowSoundVariant,
        PigSoundVariant,
        EntityType,
        Particle,
        PotionType,
        MemoryModuleType,
    );
    pub type GameEvent = super::super::data::GameEventRegistryEntry;
    pub type SoundEvent = super::super::data::SoundEventRegistryEntry;
    pub type TrimMaterial = super::super::data::TrimMaterialRegistryEntry;
    pub type TrimPattern = super::super::data::TrimPatternRegistryEntry;
    pub type DamageType = super::super::data::DamageTypeRegistryEntry;
    pub type WolfVariant = super::super::data::WolfVariantRegistryEntry;
    pub type Enchantment = super::super::data::EnchantmentRegistryEntry;
    pub type JukeboxSong = super::super::data::JukeboxSongRegistryEntry;
    pub type BannerPattern = super::super::data::BannerPatternRegistryEntry;
    pub type DecoratedPotPattern = super::super::data::DecoratedPotPatternRegistryEntry;
    pub type PaintingVariant = super::super::data::PaintingVariantRegistryEntry;
    pub type Instrument = super::super::data::InstrumentRegistryEntry;
    pub type CatVariant = super::super::data::CatTypeRegistryEntry;
    pub type FrogVariant = super::super::data::FrogVariantRegistryEntry;
    pub type ChickenVariant = super::super::data::ChickenVariantRegistryEntry;
    pub type CowVariant = super::super::data::CowVariantRegistryEntry;
    pub type PigVariant = super::super::data::PigVariantRegistryEntry;
    pub type ZombieNautilusVariant = super::super::data::ZombieNautilusVariantRegistryEntry;
    pub type SulfurCubeArchetype = super::super::data::SulfurCubeArchetypeRegistryEntry;
    pub type Dialog = super::super::data::dialog::DialogRegistryEntry;
    pub type WorldClock = super::super::data::WorldClockRegistryEntry;
    pub type Timeline = super::super::data::TimelineRegistryEntry;
}

/// The registry identifiers published by Paper.
pub mod registries {
    use super::{Key, RegistryKey, types};
    macro_rules! registry_keys {
        ($($name:ident: $ty:ident = $path:literal;)*) => {
            $(pub const $name: RegistryKey<types::$ty> =
                RegistryKey::new(Key::literal("minecraft", $path));)*

            pub const ALL: &[(&str, Key)] = &[$((stringify!($name), Key::literal("minecraft", $path))),*];
        };
    }

    registry_keys! {
        GAME_EVENT: GameEvent = "game_event";
        STRUCTURE_TYPE: StructureType = "worldgen/structure_type";
        MOB_EFFECT: MobEffect = "mob_effect";
        BLOCK: BlockType = "block";
        ITEM: ItemType = "item";
        VILLAGER_PROFESSION: VillagerProfession = "villager_profession";
        POINT_OF_INTEREST_TYPE: PoiType = "point_of_interest_type";
        VILLAGER_TYPE: VillagerType = "villager_type";
        MAP_DECORATION_TYPE: MapDecorationType = "map_decoration_type";
        MENU: MenuType = "menu";
        ATTRIBUTE: Attribute = "attribute";
        FLUID: Fluid = "fluid";
        SOUND_EVENT: SoundEvent = "sound_event";
        DATA_COMPONENT_TYPE: DataComponentType = "data_component_type";
        GAME_RULE: GameRule = "game_rule";
        BIOME: Biome = "worldgen/biome";
        STRUCTURE: Structure = "worldgen/structure";
        TRIM_MATERIAL: TrimMaterial = "trim_material";
        TRIM_PATTERN: TrimPattern = "trim_pattern";
        DAMAGE_TYPE: DamageType = "damage_type";
        WOLF_VARIANT: WolfVariant = "wolf_variant";
        WOLF_SOUND_VARIANT: WolfSoundVariant = "wolf_sound_variant";
        ENCHANTMENT: Enchantment = "enchantment";
        JUKEBOX_SONG: JukeboxSong = "jukebox_song";
        BANNER_PATTERN: BannerPattern = "banner_pattern";
        DECORATED_POT_PATTERN: DecoratedPotPattern = "decorated_pot_pattern";
        PAINTING_VARIANT: PaintingVariant = "painting_variant";
        INSTRUMENT: Instrument = "instrument";
        CAT_VARIANT: CatVariant = "cat_variant";
        CAT_SOUND_VARIANT: CatSoundVariant = "cat_sound_variant";
        FROG_VARIANT: FrogVariant = "frog_variant";
        CHICKEN_VARIANT: ChickenVariant = "chicken_variant";
        CHICKEN_SOUND_VARIANT: ChickenSoundVariant = "chicken_sound_variant";
        COW_VARIANT: CowVariant = "cow_variant";
        COW_SOUND_VARIANT: CowSoundVariant = "cow_sound_variant";
        PIG_VARIANT: PigVariant = "pig_variant";
        PIG_SOUND_VARIANT: PigSoundVariant = "pig_sound_variant";
        ZOMBIE_NAUTILUS_VARIANT: ZombieNautilusVariant = "zombie_nautilus_variant";
        SULFUR_CUBE_ARCHETYPE: SulfurCubeArchetype = "sulfur_cube_archetype";
        DIALOG: Dialog = "dialog";
        WORLD_CLOCK: WorldClock = "world_clock";
        TIMELINE: Timeline = "timeline";
        ENTITY_TYPE: EntityType = "entity_type";
        PARTICLE_TYPE: Particle = "particle_type";
        POTION: PotionType = "potion";
        MEMORY_MODULE_TYPE: MemoryModuleType = "memory_module_type";
    }
}
