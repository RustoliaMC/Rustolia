//! Resource keys and built-in registry bootstrap order for Minecraft 26.3.
use super::{HolderGetter, RegistryResult, WritableRegistry};

macro_rules! registry_keys {
    ($($name:ident => $path:literal),+ $(,)?) => {
        impl Registries {
            $(pub const $name: &'static str = concat!("minecraft:", $path);)+
            pub const ALL: &'static [(&'static str, &'static str)] = &[
                $((stringify!($name), Self::$name)),+
            ];
        }
    };
}

pub struct Registries;

registry_keys! {
    ACTIVITY => "activity",
    ATTRIBUTE => "attribute",
    BIOME_SOURCE => "worldgen/biome_source",
    BLOCK_ENTITY_TYPE => "block_entity_type",
    BLOCK_PREDICATE_TYPE => "block_predicate_type",
    BLOCK_STATE_PROVIDER_TYPE => "worldgen/block_state_provider_type",
    BLOCK => "block",
    CARVER_TYPE => "worldgen/carver_type",
    CHUNK_GENERATOR => "worldgen/chunk_generator",
    CHUNK_STATUS => "chunk_status",
    COMMAND_ARGUMENT_TYPE => "command_argument_type",
    CONSUME_EFFECT_TYPE => "consume_effect_type",
    CREATIVE_MODE_TAB => "creative_mode_tab",
    CUSTOM_STAT => "custom_stat",
    DATA_COMPONENT_PREDICATE_TYPE => "data_component_predicate_type",
    DATA_COMPONENT_TYPE => "data_component_type",
    GAME_RULE => "game_rule",
    DEBUG_SUBSCRIPTION => "debug_subscription",
    DENSITY_FUNCTION_TYPE => "worldgen/density_function_type",
    DIALOG_BODY_TYPE => "dialog_body_type",
    DIALOG_TYPE => "dialog_type",
    ENCHANTMENT_EFFECT_COMPONENT_TYPE => "enchantment_effect_component_type",
    ENCHANTMENT_ENTITY_EFFECT_TYPE => "enchantment_entity_effect_type",
    ENCHANTMENT_LEVEL_BASED_VALUE_TYPE => "enchantment_level_based_value_type",
    ENCHANTMENT_LOCATION_BASED_EFFECT_TYPE => "enchantment_location_based_effect_type",
    ENCHANTMENT_PROVIDER_TYPE => "enchantment_provider_type",
    ENCHANTMENT_VALUE_EFFECT_TYPE => "enchantment_value_effect_type",
    ENTITY_SUB_PREDICATE_TYPE => "entity_sub_predicate_type",
    ENTITY_TYPE => "entity_type",
    ENVIRONMENT_ATTRIBUTE => "environment_attribute",
    ATTRIBUTE_TYPE => "attribute_type",
    FEATURE_SIZE_TYPE => "worldgen/feature_size_type",
    FEATURE_TYPE => "worldgen/feature_type",
    FLOAT_PROVIDER_TYPE => "float_provider_type",
    FLUID => "fluid",
    FOLIAGE_PLACER_TYPE => "worldgen/foliage_placer_type",
    GAME_EVENT => "game_event",
    HEIGHT_PROVIDER_TYPE => "height_provider_type",
    INPUT_CONTROL_TYPE => "input_control_type",
    INT_PROVIDER_TYPE => "int_provider_type",
    ITEM => "item",
    SLOT_SOURCE_TYPE => "slot_source_type",
    LOOT_CONDITION_TYPE => "loot_condition_type",
    LOOT_FUNCTION_TYPE => "loot_function_type",
    LOOT_NBT_PROVIDER_TYPE => "loot_nbt_provider_type",
    CONTEXT_FLOAT_PROVIDER_TYPE => "context_float_provider_type",
    CONTEXT_INT_PROVIDER_TYPE => "context_int_provider_type",
    LOOT_POOL_ENTRY_TYPE => "loot_pool_entry_type",
    LOOT_SCORE_PROVIDER_TYPE => "loot_score_provider_type",
    MAP_DECORATION_TYPE => "map_decoration_type",
    MATERIAL_CONDITION_TYPE => "worldgen/material_condition_type",
    MATERIAL_RULE_TYPE => "worldgen/material_rule_type",
    MEMORY_MODULE_TYPE => "memory_module_type",
    MENU => "menu",
    MOB_EFFECT => "mob_effect",
    NUMBER_FORMAT_TYPE => "number_format_type",
    PARTICLE_TYPE => "particle_type",
    PLACEMENT_MODIFIER_TYPE => "worldgen/placement_modifier_type",
    POINT_OF_INTEREST_TYPE => "point_of_interest_type",
    POOL_ALIAS_BINDING => "worldgen/pool_alias_binding",
    POSITION_SOURCE_TYPE => "position_source_type",
    POS_RULE_TEST => "pos_rule_test",
    POTION => "potion",
    RECIPE_BOOK_CATEGORY => "recipe_book_category",
    RECIPE_DISPLAY => "recipe_display",
    RECIPE_SERIALIZER => "recipe_serializer",
    RECIPE_TYPE => "recipe_type",
    ROOT_PLACER_TYPE => "worldgen/root_placer_type",
    RULE_BLOCK_ENTITY_MODIFIER => "rule_block_entity_modifier",
    RULE_TEST => "rule_test",
    SENSOR_TYPE => "sensor_type",
    SLOT_DISPLAY => "slot_display",
    SOUND_EVENT => "sound_event",
    SPAWN_CONDITION_TYPE => "spawn_condition_type",
    STAT_TYPE => "stat_type",
    STRUCTURE_PIECE => "worldgen/structure_piece",
    STRUCTURE_PLACEMENT => "worldgen/structure_placement",
    STRUCTURE_POOL_ELEMENT => "worldgen/structure_pool_element",
    STRUCTURE_PROCESSOR => "worldgen/structure_processor",
    STRUCTURE_TYPE => "worldgen/structure_type",
    DIALOG_ACTION_TYPE => "dialog_action_type",
    TEST_ENVIRONMENT_DEFINITION_TYPE => "test_environment_definition_type",
    TEST_FUNCTION => "test_function",
    TEST_INSTANCE_TYPE => "test_instance_type",
    TICKET_TYPE => "ticket_type",
    TREE_DECORATOR_TYPE => "worldgen/tree_decorator_type",
    TRUNK_PLACER_TYPE => "worldgen/trunk_placer_type",
    VILLAGER_PROFESSION => "villager_profession",
    VILLAGER_TYPE => "villager_type",
    INCOMING_RPC_METHOD => "incoming_rpc_methods",
    OUTGOING_RPC_METHOD => "outgoing_rpc_methods",
    PERMISSION_TYPE => "permission_type",
    PERMISSION_CHECK_TYPE => "permission_check_type",
    CONTEXT_KEY_SET => "context_key_set",
    BANNER_PATTERN => "banner_pattern",
    BIOME => "worldgen/biome",
    BLOCK_STATE_PROVIDER => "worldgen/block_state_provider",
    CAT_SOUND_VARIANT => "cat_sound_variant",
    CAT_VARIANT => "cat_variant",
    CARVER => "worldgen/carver",
    CHAT_TYPE => "chat_type",
    CHICKEN_SOUND_VARIANT => "chicken_sound_variant",
    CHICKEN_VARIANT => "chicken_variant",
    ZOMBIE_NAUTILUS_VARIANT => "zombie_nautilus_variant",
    FEATURE => "worldgen/feature",
    COW_SOUND_VARIANT => "cow_sound_variant",
    COW_VARIANT => "cow_variant",
    DAMAGE_TYPE => "damage_type",
    DENSITY_FUNCTION => "worldgen/density_function",
    DIALOG => "dialog",
    DIMENSION_TYPE => "dimension_type",
    ENCHANTMENT_PROVIDER => "enchantment_provider",
    ENCHANTMENT => "enchantment",
    FLAT_LEVEL_GENERATOR_PRESET => "worldgen/flat_level_generator_preset",
    FROG_VARIANT => "frog_variant",
    INSTRUMENT => "instrument",
    JUKEBOX_SONG => "jukebox_song",
    MATERIAL_CONDITION => "worldgen/material_condition",
    MATERIAL_RULE => "worldgen/material_rule",
    MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST => "worldgen/multi_noise_biome_source_parameter_list",
    NOISE_SETTINGS => "worldgen/noise_settings",
    NOISE => "worldgen/noise",
    PAINTING_VARIANT => "painting_variant",
    PIG_SOUND_VARIANT => "pig_sound_variant",
    PIG_VARIANT => "pig_variant",
    PLACED_FEATURE => "worldgen/placed_feature",
    PROCESSOR_LIST => "worldgen/processor_list",
    STRUCTURE_SET => "worldgen/structure_set",
    STRUCTURE => "worldgen/structure",
    SULFUR_CUBE_ARCHETYPE => "sulfur_cube_archetype",
    TEMPLATE_POOL => "worldgen/template_pool",
    TEST_ENVIRONMENT => "test_environment",
    TEST_INSTANCE => "test_instance",
    TIMELINE => "timeline",
    TRADE_SET => "trade_set",
    TRIAL_SPAWNER_CONFIG => "trial_spawner",
    TRIGGER_TYPE => "trigger_type",
    TRIM_MATERIAL => "trim_material",
    TRIM_PATTERN => "trim_pattern",
    VILLAGER_TRADE => "villager_trade",
    WOLF_VARIANT => "wolf_variant",
    WOLF_SOUND_VARIANT => "wolf_sound_variant",
    WORLD_CLOCK => "world_clock",
    WORLD_PRESET => "worldgen/world_preset",
    DECORATED_POT_PATTERN => "decorated_pot_pattern",
    BLOCK_TRANSFORMER => "block_transformer",
    DIMENSION => "dimension",
    LEVEL_STEM => "dimension",
    LOOT_TABLE => "loot_table",
    ITEM_MODIFIER => "item_modifier",
    PREDICATE => "predicate",
    SLOT_SOURCE => "slot_source",
    CONTEXT_FLOAT_PROVIDER => "context_float_provider",
    CONTEXT_INT_PROVIDER => "context_int_provider",
    ADVANCEMENT => "advancement",
    RECIPE => "recipe",
}

impl Registries {
    pub const ROOT_REGISTRY_NAME: &'static str = "minecraft:root";

    pub fn elements_dir_path(key: &str) -> &str {
        key.split_once(':').map_or(key, |(_, path)| path)
    }
    pub fn tags_dir_path(key: &str) -> String {
        format!("tags/{}", Self::elements_dir_path(key))
    }
    pub fn components_dir_path(key: &str) -> String {
        format!("components/{}", Self::elements_dir_path(key))
    }
    pub fn level_stem_to_level(id: &str) -> Option<String> {
        super::super::core::normalize_identifier(id)
    }
    pub fn level_to_level_stem(id: &str) -> Option<String> {
        super::super::core::normalize_identifier(id)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BuiltInRegistrySpec {
    pub key: &'static str,
    pub default_key: Option<&'static str>,
    pub intrusive_holders: bool,
}

/// Host operations used by the built-in registry bootstrap. Registration happens
/// in declaration order and the root freezes before any content is loaded.
pub trait BuiltInRegistryHost {
    fn register_registry(&mut self, spec: BuiltInRegistrySpec) -> RegistryResult<()>;
    fn freeze_root(&mut self) -> RegistryResult<()>;
    fn load_contents(&mut self, spec: BuiltInRegistrySpec) -> RegistryResult<()>;
    fn lock_reference_holders(&mut self, spec: BuiltInRegistrySpec) -> RegistryResult<()>;
    fn bind_tags_to_empty(&mut self, spec: BuiltInRegistrySpec) -> RegistryResult<()>;
    fn run_freeze_listeners(&mut self, spec: BuiltInRegistrySpec) -> RegistryResult<()>;
    fn freeze_registry(&mut self, spec: BuiltInRegistrySpec) -> RegistryResult<()>;
    fn validate_registry(&mut self, spec: BuiltInRegistrySpec) -> RegistryResult<()>;
}

macro_rules! builtin_registries {
    ($($name:ident => ($key:ident, $default:expr, $intrusive:literal)),+ $(,)?) => {
        impl BuiltInRegistries {
            $(pub const $name: BuiltInRegistrySpec = BuiltInRegistrySpec {
                key: Registries::$key,
                default_key: $default,
                intrusive_holders: $intrusive,
            };)+

            pub const ALL: &'static [BuiltInRegistrySpec] = &[$(Self::$name),+];
        }
    };
}

pub struct BuiltInRegistries;

builtin_registries! {
    GAME_EVENT => (GAME_EVENT, Some("minecraft:step"), false),
    SOUND_EVENT => (SOUND_EVENT, None, false),
    FLUID => (FLUID, Some("minecraft:empty"), true),
    MOB_EFFECT => (MOB_EFFECT, None, false),
    BLOCK => (BLOCK, Some("minecraft:air"), true),
    DEBUG_SUBSCRIPTION => (DEBUG_SUBSCRIPTION, None, false),
    ENTITY_TYPE => (ENTITY_TYPE, Some("minecraft:pig"), true),
    ITEM => (ITEM, Some("minecraft:air"), true),
    POTION => (POTION, None, false),
    PARTICLE_TYPE => (PARTICLE_TYPE, None, false),
    BLOCK_ENTITY_TYPE => (BLOCK_ENTITY_TYPE, None, true),
    CUSTOM_STAT => (CUSTOM_STAT, None, false),
    CHUNK_STATUS => (CHUNK_STATUS, Some("minecraft:empty"), false),
    RULE_TEST => (RULE_TEST, None, false),
    RULE_BLOCK_ENTITY_MODIFIER => (RULE_BLOCK_ENTITY_MODIFIER, None, false),
    POS_RULE_TEST => (POS_RULE_TEST, None, false),
    MENU => (MENU, None, false),
    RECIPE_TYPE => (RECIPE_TYPE, None, false),
    RECIPE_SERIALIZER => (RECIPE_SERIALIZER, None, false),
    ATTRIBUTE => (ATTRIBUTE, None, false),
    POSITION_SOURCE_TYPE => (POSITION_SOURCE_TYPE, None, false),
    COMMAND_ARGUMENT_TYPE => (COMMAND_ARGUMENT_TYPE, None, false),
    STAT_TYPE => (STAT_TYPE, None, false),
    VILLAGER_TYPE => (VILLAGER_TYPE, Some("minecraft:plains"), false),
    VILLAGER_PROFESSION => (VILLAGER_PROFESSION, Some("minecraft:none"), false),
    POINT_OF_INTEREST_TYPE => (POINT_OF_INTEREST_TYPE, None, false),
    MEMORY_MODULE_TYPE => (MEMORY_MODULE_TYPE, Some("minecraft:dummy"), false),
    SENSOR_TYPE => (SENSOR_TYPE, Some("minecraft:dummy"), false),
    ACTIVITY => (ACTIVITY, None, false),
    LOOT_POOL_ENTRY_TYPE => (LOOT_POOL_ENTRY_TYPE, None, false),
    LOOT_FUNCTION_TYPE => (LOOT_FUNCTION_TYPE, None, false),
    LOOT_CONDITION_TYPE => (LOOT_CONDITION_TYPE, None, false),
    CONTEXT_FLOAT_PROVIDER_TYPE => (CONTEXT_FLOAT_PROVIDER_TYPE, None, false),
    CONTEXT_INT_PROVIDER_TYPE => (CONTEXT_INT_PROVIDER_TYPE, None, false),
    LOOT_NBT_PROVIDER_TYPE => (LOOT_NBT_PROVIDER_TYPE, None, false),
    LOOT_SCORE_PROVIDER_TYPE => (LOOT_SCORE_PROVIDER_TYPE, None, false),
    FLOAT_PROVIDER_TYPE => (FLOAT_PROVIDER_TYPE, None, false),
    INT_PROVIDER_TYPE => (INT_PROVIDER_TYPE, None, false),
    HEIGHT_PROVIDER_TYPE => (HEIGHT_PROVIDER_TYPE, None, false),
    BLOCK_PREDICATE_TYPE => (BLOCK_PREDICATE_TYPE, None, false),
    CARVER_TYPE => (CARVER_TYPE, None, false),
    FEATURE_TYPE => (FEATURE_TYPE, None, false),
    STRUCTURE_PLACEMENT => (STRUCTURE_PLACEMENT, None, false),
    STRUCTURE_PIECE => (STRUCTURE_PIECE, None, false),
    STRUCTURE_TYPE => (STRUCTURE_TYPE, None, false),
    PLACEMENT_MODIFIER_TYPE => (PLACEMENT_MODIFIER_TYPE, None, false),
    BLOCK_STATE_PROVIDER_TYPE => (BLOCK_STATE_PROVIDER_TYPE, None, false),
    FOLIAGE_PLACER_TYPE => (FOLIAGE_PLACER_TYPE, None, false),
    TRUNK_PLACER_TYPE => (TRUNK_PLACER_TYPE, None, false),
    ROOT_PLACER_TYPE => (ROOT_PLACER_TYPE, None, false),
    TREE_DECORATOR_TYPE => (TREE_DECORATOR_TYPE, None, false),
    FEATURE_SIZE_TYPE => (FEATURE_SIZE_TYPE, None, false),
    BIOME_SOURCE => (BIOME_SOURCE, None, false),
    CHUNK_GENERATOR => (CHUNK_GENERATOR, None, false),
    MATERIAL_CONDITION_TYPE => (MATERIAL_CONDITION_TYPE, None, false),
    MATERIAL_RULE_TYPE => (MATERIAL_RULE_TYPE, None, false),
    DENSITY_FUNCTION_TYPE => (DENSITY_FUNCTION_TYPE, None, false),
    STRUCTURE_PROCESSOR => (STRUCTURE_PROCESSOR, None, false),
    STRUCTURE_POOL_ELEMENT => (STRUCTURE_POOL_ELEMENT, None, false),
    POOL_ALIAS_BINDING_TYPE => (POOL_ALIAS_BINDING, None, false),
    CREATIVE_MODE_TAB => (CREATIVE_MODE_TAB, None, false),
    TRIGGER_TYPES => (TRIGGER_TYPE, None, false),
    NUMBER_FORMAT_TYPE => (NUMBER_FORMAT_TYPE, None, false),
    DATA_COMPONENT_TYPE => (DATA_COMPONENT_TYPE, None, false),
    GAME_RULE => (GAME_RULE, None, false),
    ENTITY_SUB_PREDICATE_TYPE => (ENTITY_SUB_PREDICATE_TYPE, None, false),
    DATA_COMPONENT_PREDICATE_TYPE => (DATA_COMPONENT_PREDICATE_TYPE, None, false),
    MAP_DECORATION_TYPE => (MAP_DECORATION_TYPE, None, false),
    ENCHANTMENT_EFFECT_COMPONENT_TYPE => (ENCHANTMENT_EFFECT_COMPONENT_TYPE, None, false),
    ENCHANTMENT_LEVEL_BASED_VALUE_TYPE => (ENCHANTMENT_LEVEL_BASED_VALUE_TYPE, None, false),
    ENCHANTMENT_ENTITY_EFFECT_TYPE => (ENCHANTMENT_ENTITY_EFFECT_TYPE, None, false),
    ENCHANTMENT_LOCATION_BASED_EFFECT_TYPE => (ENCHANTMENT_LOCATION_BASED_EFFECT_TYPE, None, false),
    ENCHANTMENT_VALUE_EFFECT_TYPE => (ENCHANTMENT_VALUE_EFFECT_TYPE, None, false),
    ENCHANTMENT_PROVIDER_TYPE => (ENCHANTMENT_PROVIDER_TYPE, None, false),
    CONSUME_EFFECT_TYPE => (CONSUME_EFFECT_TYPE, None, false),
    RECIPE_DISPLAY => (RECIPE_DISPLAY, None, false),
    SLOT_DISPLAY => (SLOT_DISPLAY, None, false),
    RECIPE_BOOK_CATEGORY => (RECIPE_BOOK_CATEGORY, None, false),
    TICKET_TYPE => (TICKET_TYPE, None, false),
    INCOMING_RPC_METHOD => (INCOMING_RPC_METHOD, None, false),
    OUTGOING_RPC_METHOD => (OUTGOING_RPC_METHOD, None, false),
    TEST_ENVIRONMENT_DEFINITION_TYPE => (TEST_ENVIRONMENT_DEFINITION_TYPE, None, false),
    TEST_INSTANCE_TYPE => (TEST_INSTANCE_TYPE, None, false),
    SPAWN_CONDITION_TYPE => (SPAWN_CONDITION_TYPE, None, false),
    DIALOG_TYPE => (DIALOG_TYPE, None, false),
    DIALOG_ACTION_TYPE => (DIALOG_ACTION_TYPE, None, false),
    INPUT_CONTROL_TYPE => (INPUT_CONTROL_TYPE, None, false),
    DIALOG_BODY_TYPE => (DIALOG_BODY_TYPE, None, false),
    PERMISSION_TYPE => (PERMISSION_TYPE, None, false),
    PERMISSION_CHECK_TYPE => (PERMISSION_CHECK_TYPE, None, false),
    ENVIRONMENT_ATTRIBUTE => (ENVIRONMENT_ATTRIBUTE, None, false),
    ATTRIBUTE_TYPE => (ATTRIBUTE_TYPE, None, false),
    SLOT_SOURCE_TYPE => (SLOT_SOURCE_TYPE, None, false),
    CONTEXT_KEY_SET => (CONTEXT_KEY_SET, None, false),
    TEST_FUNCTION => (TEST_FUNCTION, None, false),
}

impl BuiltInRegistries {
    pub fn bootstrap<H: BuiltInRegistryHost>(
        host: &mut H,
        after_load: impl FnOnce(&mut H) -> RegistryResult<()>,
    ) -> RegistryResult<()> {
        for &spec in Self::ALL {
            host.register_registry(spec)?;
        }
        host.freeze_root()?;
        for &spec in Self::ALL {
            host.load_contents(spec)?;
            host.lock_reference_holders(spec)?;
        }
        after_load(host)?;
        for &spec in Self::ALL {
            host.bind_tags_to_empty(spec)?;
            host.run_freeze_listeners(spec)?;
            host.freeze_registry(spec)?;
        }
        for &spec in Self::ALL {
            host.validate_registry(spec)?;
        }
        Ok(())
    }

    pub fn acquire_bootstrap_registration_lookup<T>(
        registry: &impl WritableRegistry<T>,
    ) -> RegistryResult<Box<dyn HolderGetter<T> + '_>> {
        registry.create_registration_lookup()
    }
}
