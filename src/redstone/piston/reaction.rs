//! BlockBehaviour.Properties.pushReaction for the pinned Blocks registry.
//! The existing metadata snapshot has the destroy speed and block-entity
//! flag, but not this property. Include legacy/full-copy families here.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reaction {
    Air,
    Move,
    Push,
    Pop,
    Block,
}

pub(super) fn reaction(registry: &RegistrySnapshot, id: u32, state: &BlockState) -> Reaction {
    use Reaction::*;
    let Some(meta) = registry.block_metadata(id) else {
        return Block;
    };
    if meta.is_air {
        return Air;
    }
    if base(&state.name) {
        return if extended(state) { Block } else { Move };
    }
    let Some(name) = state.name.strip_prefix("minecraft:") else {
        return Block;
    };
    if meta.destroy_speed == -1.0
        || matches!(
            name,
            "anvil"
                | "chipped_anvil"
                | "damaged_anvil"
                | "barrier"
                | "bedrock"
                | "command_block"
                | "repeating_command_block"
                | "chain_command_block"
                | "crying_obsidian"
                | "end_gateway"
                | "end_portal"
                | "end_portal_frame"
                | "grindstone"
                | "jigsaw"
                | "lodestone"
                | "moving_piston"
                | "nether_portal"
                | "obsidian"
                | "piston_head"
                | "reinforced_deepslate"
                | "respawn_anchor"
                | "structure_block"
        )
    {
        return Block;
    }
    if name.ends_with("_glazed_terracotta") {
        return Push;
    }
    if popped(name) {
        return Pop;
    }
    if meta.has_block_entity { Block } else { Move }
}

fn popped(name: &str) -> bool {
    if name.starts_with("potted_")
        || !name.starts_with("dead_")
            && (name.ends_with("_coral")
                || name.ends_with("_coral_fan")
                || name.ends_with("_coral_wall_fan"))
        || [
            "_bed",
            "_button",
            "_candle",
            "_candle_cake",
            "_door",
            "_head",
            "_leaves",
            "_pressure_plate",
            "_sapling",
            "_shulker_box",
            "_skull",
            "_torch",
            "_tulip",
            "_amethyst_bud",
            "copper_golem_statue",
            "copper_lantern",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix))
    {
        return true;
    }
    matches!(
        name,
        "allium"
            | "amethyst_cluster"
            | "attached_melon_stem"
            | "attached_pumpkin_stem"
            | "azalea"
            | "azure_bluet"
            | "bamboo"
            | "beetroots"
            | "bell"
            | "big_dripleaf"
            | "big_dripleaf_stem"
            | "blue_orchid"
            | "brittle_ice"
            | "brown_mushroom"
            | "bubble_column"
            | "budding_amethyst"
            | "bush"
            | "cactus"
            | "cactus_flower"
            | "cake"
            | "candle"
            | "candle_cake"
            | "carrots"
            | "carved_pumpkin"
            | "cave_vines"
            | "cave_vines_plant"
            | "chorus_flower"
            | "chorus_plant"
            | "closed_eyeblossom"
            | "cobweb"
            | "cocoa"
            | "comparator"
            | "cornflower"
            | "crimson_fungus"
            | "crimson_roots"
            | "dandelion"
            | "dead_bush"
            | "decorated_pot"
            | "dragon_egg"
            | "fern"
            | "fire"
            | "firefly_bush"
            | "flower_pot"
            | "flowering_azalea"
            | "frogspawn"
            | "glow_lichen"
            | "golden_dandelion"
            | "hanging_roots"
            | "ice_crystal"
            | "icicle"
            | "jack_o_lantern"
            | "kelp"
            | "kelp_plant"
            | "ladder"
            | "lantern"
            | "large_fern"
            | "lava"
            | "leaf_litter"
            | "lever"
            | "lilac"
            | "lily_of_the_valley"
            | "lily_pad"
            | "mangrove_propagule"
            | "melon"
            | "melon_stem"
            | "moss_block"
            | "moss_carpet"
            | "nether_sprouts"
            | "nether_wart"
            | "open_eyeblossom"
            | "oxeye_daisy"
            | "pale_hanging_moss"
            | "pale_moss_block"
            | "pale_moss_carpet"
            | "peony"
            | "pink_petals"
            | "pitcher_crop"
            | "pitcher_plant"
            | "pointed_dripstone"
            | "poppy"
            | "potatoes"
            | "pumpkin"
            | "pumpkin_stem"
            | "red_mushroom"
            | "red_shrub"
            | "redstone_wire"
            | "repeater"
            | "resin_clump"
            | "rose_bush"
            | "scaffolding"
            | "sculk_vein"
            | "sea_pickle"
            | "seagrass"
            | "shelf_mushroom"
            | "short_dry_grass"
            | "short_grass"
            | "shulker_box"
            | "small_dripleaf"
            | "snow"
            | "soul_fire"
            | "soul_lantern"
            | "spore_blossom"
            | "structure_void"
            | "sugar_cane"
            | "sulfur_spike"
            | "sunflower"
            | "suspicious_gravel"
            | "suspicious_sand"
            | "sweet_berry_bush"
            | "tall_dry_grass"
            | "tall_grass"
            | "tall_seagrass"
            | "torch"
            | "torchflower"
            | "torchflower_crop"
            | "tripwire"
            | "tripwire_hook"
            | "turtle_egg"
            | "twisting_vines"
            | "twisting_vines_plant"
            | "vine"
            | "warped_fungus"
            | "warped_roots"
            | "water"
            | "weeping_vines"
            | "weeping_vines_plant"
            | "wheat"
            | "wildflowers"
            | "wither_rose"
    )
}
