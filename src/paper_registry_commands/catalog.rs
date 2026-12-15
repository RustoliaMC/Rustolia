//! API and game registry identities and their wrapper capabilities.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegistryKind {
    BuiltIn,
    DataDriven,
    ApiOnly,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SerializationUpdate {
    None,
    Attribute,
    Enchantment,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegistryEntryMeta {
    pub kind: RegistryKind,
    pub delayed: bool,
    pub uses_holder: bool,
    pub supports_direct: bool,
    pub writable: bool,
    pub buildable: bool,
    pub serialization_update: SerializationUpdate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegistryEntry {
    pub id: RegistryId,
    pub api_key: &'static str,
    pub game_key: &'static str,
    pub legacy_type: &'static str,
    pub meta: RegistryEntryMeta,
}

macro_rules! registries {
    ($(($id:ident, $api:literal, $game:literal, $legacy:literal, $kind:ident,
        $delayed:literal, $holder:literal, $write:literal, $build:literal, $update:ident),)*) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum RegistryId { $($id,)* }

        pub static PAPER_REGISTRIES: &[RegistryEntry] = &[$(RegistryEntry {
            id: RegistryId::$id,
            api_key: concat!("minecraft:", $api),
            game_key: concat!("minecraft:", $game),
            legacy_type: $legacy,
            meta: RegistryEntryMeta {
                kind: RegistryKind::$kind,
                delayed: $delayed,
                uses_holder: !matches!(RegistryKind::$kind, RegistryKind::ApiOnly),
                supports_direct: $holder,
                writable: $write,
                buildable: $build,
                serialization_update: SerializationUpdate::$update,
            },
        },)*];

        impl RegistryId {
            pub fn entry(self) -> &'static RegistryEntry {
                &PAPER_REGISTRIES[self as usize]
            }
        }
    };
}

registries! {
    (GAME_EVENT, "game_event", "game_event", "GameEvent", BuiltIn, false, false, true, true, None),
    (STRUCTURE_TYPE, "worldgen/structure_type", "worldgen/structure_type", "StructureType", BuiltIn, false, false, false, false, None),
    (MOB_EFFECT, "mob_effect", "mob_effect", "PotionEffectType", BuiltIn, false, false, false, false, None),
    (BLOCK, "block", "block", "BlockType", BuiltIn, false, false, false, false, None),
    (ITEM, "item", "item", "ItemType", BuiltIn, false, false, false, false, None),
    (VILLAGER_PROFESSION, "villager_profession", "villager_profession", "Villager.Profession", BuiltIn, false, false, false, false, None),
    (VILLAGER_TYPE, "villager_type", "villager_type", "Villager.Type", BuiltIn, false, false, false, false, None),
    (MAP_DECORATION_TYPE, "map_decoration_type", "map_decoration_type", "MapCursor.Type", BuiltIn, false, false, false, false, None),
    (MENU, "menu", "menu", "MenuType", BuiltIn, false, false, false, false, None),
    (ATTRIBUTE, "attribute", "attribute", "Attribute", BuiltIn, false, false, false, false, Attribute),
    (FLUID, "fluid", "fluid", "Fluid", BuiltIn, false, false, false, false, None),
    (SOUND_EVENT, "sound_event", "sound_event", "Sound", BuiltIn, false, true, false, true, None),
    (DATA_COMPONENT_TYPE, "data_component_type", "data_component_type", "DataComponentType", BuiltIn, false, false, false, false, None),
    (GAME_RULE, "game_rule", "game_rule", "GameRule", BuiltIn, false, false, false, false, None),
    (POINT_OF_INTEREST_TYPE, "point_of_interest_type", "point_of_interest_type", "PoiType", BuiltIn, false, false, false, false, None),
    (BIOME, "worldgen/biome", "worldgen/biome", "Biome", DataDriven, true, false, false, false, None),
    (STRUCTURE, "worldgen/structure", "worldgen/structure", "Structure", DataDriven, true, false, false, false, None),
    (TRIM_MATERIAL, "trim_material", "trim_material", "TrimMaterial", DataDriven, true, true, true, true, None),
    (TRIM_PATTERN, "trim_pattern", "trim_pattern", "TrimPattern", DataDriven, true, true, true, true, None),
    (DAMAGE_TYPE, "damage_type", "damage_type", "DamageType", DataDriven, true, false, true, true, None),
    (WOLF_VARIANT, "wolf_variant", "wolf_variant", "Wolf.Variant", DataDriven, true, false, true, true, None),
    (WOLF_SOUND_VARIANT, "wolf_sound_variant", "wolf_sound_variant", "Wolf.SoundVariant", DataDriven, false, false, false, false, None),
    (ENCHANTMENT, "enchantment", "enchantment", "Enchantment", DataDriven, true, false, true, true, Enchantment),
    (JUKEBOX_SONG, "jukebox_song", "jukebox_song", "JukeboxSong", DataDriven, true, false, true, true, None),
    (BANNER_PATTERN, "banner_pattern", "banner_pattern", "PatternType", DataDriven, true, true, true, true, None),
    (DECORATED_POT_PATTERN, "decorated_pot_pattern", "decorated_pot_pattern", "PotPatternType", DataDriven, false, false, true, true, None),
    (PAINTING_VARIANT, "painting_variant", "painting_variant", "Art", DataDriven, true, false, true, true, None),
    (INSTRUMENT, "instrument", "instrument", "MusicInstrument", DataDriven, true, true, true, true, None),
    (CAT_VARIANT, "cat_variant", "cat_variant", "Cat.Type", DataDriven, true, false, true, true, None),
    (CAT_SOUND_VARIANT, "cat_sound_variant", "cat_sound_variant", "Cat.SoundVariant", DataDriven, false, false, false, false, None),
    (FROG_VARIANT, "frog_variant", "frog_variant", "Frog.Variant", DataDriven, true, false, true, true, None),
    (CHICKEN_VARIANT, "chicken_variant", "chicken_variant", "Chicken.Variant", DataDriven, false, false, true, true, None),
    (CHICKEN_SOUND_VARIANT, "chicken_sound_variant", "chicken_sound_variant", "Chicken.SoundVariant", DataDriven, false, false, false, false, None),
    (COW_VARIANT, "cow_variant", "cow_variant", "Cow.Variant", DataDriven, false, false, true, true, None),
    (COW_SOUND_VARIANT, "cow_sound_variant", "cow_sound_variant", "Cow.SoundVariant", DataDriven, false, false, false, false, None),
    (PIG_VARIANT, "pig_variant", "pig_variant", "Pig.Variant", DataDriven, false, false, true, true, None),
    (PIG_SOUND_VARIANT, "pig_sound_variant", "pig_sound_variant", "Pig.SoundVariant", DataDriven, false, false, false, false, None),
    (ZOMBIE_NAUTILUS_VARIANT, "zombie_nautilus_variant", "zombie_nautilus_variant", "ZombieNautilus.Variant", DataDriven, false, false, true, true, None),
    (SULFUR_CUBE_ARCHETYPE, "sulfur_cube_archetype", "sulfur_cube_archetype", "SulfurCube.Archetype", DataDriven, false, false, true, true, None),
    (DIALOG, "dialog", "dialog", "Dialog", DataDriven, false, true, true, true, None),
    (WORLD_CLOCK, "world_clock", "world_clock", "WorldClock", DataDriven, false, false, true, true, None),
    (TIMELINE, "timeline", "timeline", "Timeline", DataDriven, false, false, true, true, None),
    (ENTITY_TYPE, "entity_type", "entity_type", "EntityType", ApiOnly, false, false, false, false, None),
    (PARTICLE_TYPE, "particle_type", "particle_type", "Particle", ApiOnly, false, false, false, false, None),
    (POTION, "potion", "potion", "PotionType", ApiOnly, false, false, false, false, None),
    (MEMORY_MODULE_TYPE, "memory_module_type", "memory_module_type", "MemoryKey", ApiOnly, false, false, false, false, None),
}

pub fn by_api_key(key: &str) -> Option<RegistryId> {
    PAPER_REGISTRIES
        .iter()
        .find(|entry| entry.api_key == key)
        .map(|entry| entry.id)
}

pub fn by_game_key(key: &str) -> Option<RegistryId> {
    PAPER_REGISTRIES
        .iter()
        .find(|entry| entry.game_key == key)
        .map(|entry| entry.id)
}

pub fn by_legacy_type(name: &str) -> Option<RegistryId> {
    PAPER_REGISTRIES
        .iter()
        .find(|entry| entry.legacy_type == name)
        .map(|entry| entry.id)
}
