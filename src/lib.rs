//! Rust implementations of Canvas region ownership, tick control and scheduling.

pub mod advancements;
pub mod anvil;
pub mod armor;
pub mod assets_path;
mod attributes;
pub mod auxiliary;
pub mod block_state;
pub mod blocks_extra;
pub mod books;
pub use play::boss;
pub mod brewing;
pub mod bstats;
pub use rustolia_compat_models::{
    bukkit_api_block_data, bukkit_api_blocks, bukkit_api_core, bukkit_api_entity,
    bukkit_api_events, bukkit_api_inventory, bukkit_api_misc, bukkit_api_systems,
    craftbukkit_block_data, craftbukkit_core, craftbukkit_entity_am, craftbukkit_entity_nz,
    craftbukkit_inventory, craftbukkit_misc, paper_api_events, paper_api_legacy,
    paper_api_plugin_cmd, paper_api_registry, paper_api_surfaces, paper_destroystokyo_blocks,
    paper_registry_commands,
};
pub mod canvas_runtime;
pub mod canvas_vendor_api;
pub mod chat;
pub mod chunk;
pub mod chunk_wire;
mod civil_time;
pub mod climate;
pub mod clocks;
pub mod command_args;
pub mod command_exec;
pub mod commands;
pub mod components;
pub mod config;
pub mod consumption;
pub mod core_math;
pub mod crafting;
pub use rustolia_core::crypto;
pub mod data;
pub mod data_worldgen_loot;
pub use rustolia_datafix::{
    dataconverter_core, dataconverter_v99, dataconverter_v2000, dataconverter_v3500,
    datafix_fixes_ae, datafix_fixes_eo, datafix_fixes_oz, datafix_schemas_legacy,
    datafix_schemas_modern,
};
pub mod datapack;
pub mod dialog;
mod difficulty;
pub mod drops;
pub mod effects;
pub mod enchanting;
pub mod enchantment_system;
pub mod enchantments;
pub mod entity;
pub use rustolia_entity_models::{
    entity_ai_behaviors, entity_ai_core, entity_animals_variants, entity_combat_vehicles,
    entity_core, living_combat,
};
pub mod experience;
pub mod filefix;
pub mod fluids;
pub mod furnace;
pub mod gamerules;
pub mod gametest;
pub mod generation;
pub mod global;
pub mod grindstone;
pub use rustolia_core::{holder, noise, random, region, tick, ticket};
pub mod hopper;
pub mod item_behaviors_inventory;
pub mod item_components_crafting;
pub mod jsonrpc;
pub mod level;
pub mod lighting;
pub mod loom;
pub mod loot;
pub mod loot_providers;
pub mod loot_tables;
pub mod maps;
pub mod menu;
mod mobs;
pub use rustolia_nbt as nbt;
pub mod network_core;
pub mod packs;
pub mod paper_components_moonrise;
pub mod paper_server_runtime;
#[cfg(test)]
mod parity_harness;
pub mod phys;
pub mod physics;
pub mod play;
pub mod player_data;
pub mod plugin_host;
pub mod portal;
pub mod predicates;
pub mod properties;
pub mod protocol;
pub mod protocol_game;
pub mod queue;
mod redstone;
pub mod registry;
pub mod rust_plugins;
pub mod scheduler;
pub(crate) mod sculk;
pub mod server;
pub mod server_services;
pub mod smithing;
pub mod status;
pub mod stonecutter;
pub mod stopwatches;
pub mod storage;
pub mod targeting;
pub mod task;
pub mod terrain;
mod thrown;
pub mod trading;
pub mod triggers;
pub mod util_runtime;
pub mod value_providers;
pub mod weather;
pub mod world_level_chunks;
pub mod world_subsystems;
pub mod worldgen_core;
pub mod worldgen_density;
pub mod worldgen_placement;
pub mod worldgen_templates;

pub use rustolia_runtime_models::{
    environment_attributes, moonrise_paper, paper_config_runtime, paper_plugin_lifecycle,
    profiling, util_core,
};
pub use rustolia_world_models::{data_core, nbt_tags_server, world_level_core, world_misc_core};
