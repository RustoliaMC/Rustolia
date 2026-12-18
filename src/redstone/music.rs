//! Instrument ids follow NoteBlockInstrument.ordinal(), including the
//! non-monotonic weathered/oxidized trumpet order.
use super::*;

pub(crate) const NOTE: &str = "minecraft:note_block";
pub(crate) const PLAY: &str = "minecraft:note_block_play";
pub(crate) const HEAD: u8 = 20;
pub(crate) const CUSTOM_HEAD: u8 = 26;
const NAMES: [&str; 27] = [
    "harp",
    "basedrum",
    "snare",
    "hat",
    "bass",
    "flute",
    "bell",
    "guitar",
    "chime",
    "xylophone",
    "iron_xylophone",
    "cow_bell",
    "didgeridoo",
    "bit",
    "banjo",
    "pling",
    "trumpet",
    "trumpet_exposed",
    "trumpet_oxidized",
    "trumpet_weathered",
    "zombie",
    "skeleton",
    "creeper",
    "dragon",
    "wither_skeleton",
    "piglin",
    "custom_head",
];

pub(crate) fn instrument(state: &BlockState) -> u8 {
    let name = prop(state, "instrument");
    NAMES.iter().position(|&s| s == name).unwrap_or(0) as u8
}

pub(crate) fn can_play(state: &BlockState, air_above: impl FnOnce() -> bool) -> bool {
    instrument(state) >= HEAD || air_above()
}

pub(crate) fn sound(id: u8) -> Option<String> {
    let name = *NAMES.get(id as usize)?;
    Some(match id {
        CUSTOM_HEAD => "minecraft:ui.button.click".into(),
        23 => "minecraft:block.note_block.imitate.ender_dragon".into(),
        HEAD.. => format!("minecraft:block.note_block.imitate.{name}"),
        _ => format!("minecraft:block.note_block.{name}"),
    })
}

// Old registry snapshots lack the per-state instrument. Keep the dedicated
// instruments and common material families playable until a fresh export.
fn legacy(name: &str) -> u8 {
    let name = name.strip_prefix("minecraft:").unwrap_or_default();
    match name {
        "zombie_head" => 20,
        "skeleton_skull" => 21,
        "creeper_head" => 22,
        "dragon_head" => 23,
        "wither_skeleton_skull" => 24,
        "piglin_head" => 25,
        "player_head" => 26,
        "clay" => 5,
        "gold_block" => 6,
        "packed_ice" => 8,
        "bone_block" => 9,
        "iron_block" => 10,
        "soul_sand" => 11,
        "pumpkin" => 12,
        "emerald_block" => 13,
        "hay_block" => 14,
        "glowstone" => 15,
        "sand" | "red_sand" | "gravel" | "suspicious_sand" | "suspicious_gravel" | "heavy_core" => {
            2
        }
        "glass" | "sea_lantern" | "beacon" | "conduit" => 3,
        "chiseled_packed_ice" | "brittle_ice" | "ice_crystal" | "icicle" => 8,
        n if n.starts_with("packed_ice_brick") => 8,
        n if n.ends_with("_concrete_powder") => 2,
        n if n.ends_with("_glass") || n.ends_with("glass_pane") => 3,
        n if n.ends_with("_wool") || n.ends_with("_wool_stairs") || n.ends_with("_wool_slab") => 7,
        n if n.starts_with("infested_") || n.starts_with("snow_brick") => 0,
        "grindstone" | "lodestone" | "iron_door" | "iron_trapdoor" => 0,
        n if n.ends_with("copper_door")
            || n.ends_with("copper_trapdoor")
            || n.ends_with("_weighted_pressure_plate") =>
        {
            0
        }
        "stone_pressure_plate"
        | "polished_blackstone_pressure_plate"
        | "nether_brick_fence"
        | "petrified_oak_slab" => 1,
        "bamboo_mosaic"
        | "mangrove_roots"
        | "bamboo_block"
        | "stripped_bamboo_block"
        | "note_block"
        | "bookshelf"
        | "chiseled_bookshelf"
        | "chest"
        | "crafting_table"
        | "jukebox"
        | "brown_mushroom_block"
        | "red_mushroom_block"
        | "mushroom_stem"
        | "trapped_chest"
        | "daylight_detector"
        | "loom"
        | "barrel"
        | "cartography_table"
        | "fletching_table"
        | "lectern"
        | "smithing_table"
        | "campfire"
        | "soul_campfire"
        | "composter"
        | "bee_nest"
        | "beehive" => 4,
        n if [
            "_planks",
            "_log",
            "_wood",
            "crimson_stem",
            "warped_stem",
            "_hyphae",
            "_shelf",
            "_sign",
            "_banner",
            "_door",
            "_trapdoor",
            "_pressure_plate",
            "_fence",
            "_fence_gate",
        ]
        .iter()
        .any(|suffix| n.ends_with(suffix)) =>
        {
            4
        }
        n if n.ends_with("_stairs") || n.ends_with("_slab") => {
            match n.rsplit_once('_').unwrap().0 {
                "oak" | "spruce" | "birch" | "jungle" | "acacia" | "dark_oak" | "pale_oak"
                | "cherry" | "poplar" | "mangrove" | "crimson" | "warped" | "bamboo"
                | "bamboo_mosaic" => 4,
                base if base.ends_with("cut_copper") => copper(base),
                _ => 1,
            }
        }
        "copper_block"
        | "waxed_copper_block"
        | "exposed_copper"
        | "weathered_copper"
        | "oxidized_copper"
        | "waxed_exposed_copper"
        | "waxed_weathered_copper"
        | "waxed_oxidized_copper" => copper(name),
        n if n.ends_with("cut_copper") || n.ends_with("chiseled_copper") => copper(n),
        "granite"
        | "polished_granite"
        | "diorite"
        | "polished_diorite"
        | "andesite"
        | "polished_andesite"
        | "bedrock"
        | "dispenser"
        | "bricks"
        | "obsidian"
        | "spawner"
        | "creaking_heart"
        | "furnace"
        | "netherrack"
        | "basalt"
        | "polished_basalt"
        | "resin_block"
        | "enchanting_table"
        | "end_portal_frame"
        | "ender_chest"
        | "quartz_block"
        | "chiseled_quartz_block"
        | "quartz_pillar"
        | "dropper"
        | "prismarine"
        | "dark_prismarine"
        | "terracotta"
        | "coal_block"
        | "smooth_quartz"
        | "purpur_block"
        | "purpur_pillar"
        | "magma_block"
        | "observer"
        | "smoker"
        | "blast_furnace"
        | "stonecutter"
        | "warped_nylium"
        | "crimson_nylium"
        | "crying_obsidian"
        | "respawn_anchor"
        | "tuff"
        | "polished_tuff"
        | "chiseled_tuff"
        | "sulfur"
        | "potent_sulfur"
        | "polished_sulfur"
        | "chiseled_sulfur"
        | "cinnabar"
        | "polished_cinnabar"
        | "chiseled_cinnabar"
        | "calcite"
        | "calcite_pillar"
        | "polished_calcite"
        | "dripstone_block"
        | "sulfur_spike"
        | "deepslate"
        | "cobbled_deepslate"
        | "polished_deepslate"
        | "deepslate_tiles"
        | "chiseled_deepslate"
        | "cracked_deepslate_tiles"
        | "smooth_basalt"
        | "raw_iron_block"
        | "raw_copper_block"
        | "raw_gold_block"
        | "reinforced_deepslate"
        | "trial_spawner"
        | "vault" => 1,
        n if n.starts_with("dead_") && n.contains("_coral") => 1,
        n if [
            "stone",
            "_bricks",
            "_concrete",
            "_ore",
            "_wall",
            "_terracotta",
            "_coral_block",
        ]
        .iter()
        .any(|suffix| n.ends_with(suffix)) =>
        {
            1
        }
        _ => 0,
    }
}

fn copper(name: &str) -> u8 {
    let name = name.strip_prefix("waxed_").unwrap_or(name);
    match name.split('_').next() {
        Some("exposed") => 17,
        Some("oxidized") => 18,
        Some("weathered") => 19,
        _ => 16,
    }
}

fn next_note(note: u8) -> u8 {
    (note + 1) % 25
}

pub(crate) fn tune(registry: &RegistrySnapshot, state: &BlockState) -> u32 {
    let note = prop(state, "note").parse::<u8>().unwrap_or(0);
    change(registry, state, "note", &next_note(note).to_string())
}

pub(crate) fn invert(registry: &RegistrySnapshot, state: &BlockState) -> u32 {
    change(
        registry,
        state,
        "inverted",
        boolean(prop(state, "inverted") != "true"),
    )
}

pub(crate) fn power(registry: &RegistrySnapshot, state: &BlockState, value: u8) -> u32 {
    change(registry, state, "power", LEVELS[value as usize])
}

impl Signals<'_> {
    pub(crate) fn note_shape(&self, pos: Pos, state: &BlockState) -> Option<u32> {
        let instrument_at = |dir| {
            let id = (self.read)(offset(pos, dir))?;
            match self.registry.block_metadata(id)?.instrument {
                u8::MAX => Some(legacy(&self.registry.block_state(id)?.name)),
                i if i <= CUSTOM_HEAD => Some(i),
                _ => None,
            }
        };
        let above = instrument_at(1)?;
        let id = if above >= HEAD {
            above
        } else {
            let below = instrument_at(0)?;
            if below < HEAD { below } else { 0 }
        };
        Some(change(
            self.registry,
            state,
            "instrument",
            NAMES[id as usize],
        ))
    }
    pub(crate) fn skull_placement(&self, pos: Pos, state: &BlockState) -> Option<u32> {
        Some(change(
            self.registry,
            state,
            "powered",
            boolean(self.powered_at(pos)?),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_materials_and_special_instruments() {
        for (block, expected) in [
            ("oak_log", "bass"),
            ("bamboo_slab", "bass"),
            ("crimson_stem", "bass"),
            ("chest", "bass"),
            ("sand", "snare"),
            ("gravel", "snare"),
            ("lime_concrete_powder", "snare"),
            ("glass", "hat"),
            ("sea_lantern", "hat"),
            ("beacon", "hat"),
            ("stone", "basedrum"),
            ("diamond_ore", "basedrum"),
            ("obsidian", "basedrum"),
            ("terracotta", "basedrum"),
            ("red_glazed_terracotta", "basedrum"),
            ("gold_block", "bell"),
            ("clay", "flute"),
            ("packed_ice", "chime"),
            ("blue_wool", "guitar"),
            ("bone_block", "xylophone"),
            ("iron_block", "iron_xylophone"),
            ("soul_sand", "cow_bell"),
            ("pumpkin", "didgeridoo"),
            ("emerald_block", "bit"),
            ("hay_block", "banjo"),
            ("glowstone", "pling"),
            ("waxed_weathered_cut_copper_stairs", "trumpet_weathered"),
            ("oxidized_chiseled_copper", "trumpet_oxidized"),
            ("carved_pumpkin", "harp"),
            ("melon_stem", "harp"),
            ("lodestone", "harp"),
        ] {
            assert_eq!(
                NAMES[usize::from(legacy(&format!("minecraft:{block}")))],
                expected,
                "{block}"
            );
        }
    }

    #[test]
    fn notes_wrap_and_only_heads_play_under_cover() {
        for note in 0..24 {
            assert_eq!(next_note(note), note + 1);
        }
        assert_eq!(next_note(24), 0);
        for (index, name) in NAMES.iter().enumerate() {
            let state = BlockState {
                name: NOTE.into(),
                properties: vec![("instrument".into(), (*name).into())],
            };
            assert!(can_play(&state, || true));
            assert_eq!(can_play(&state, || false), index >= 20);
        }
        for (block, mob) in [
            ("zombie_head", "zombie"),
            ("skeleton_skull", "skeleton"),
            ("creeper_head", "creeper"),
            ("dragon_head", "ender_dragon"),
            ("wither_skeleton_skull", "wither_skeleton"),
            ("piglin_head", "piglin"),
        ] {
            assert_eq!(
                sound(legacy(&format!("minecraft:{block}"))),
                Some(format!("minecraft:block.note_block.imitate.{mob}"))
            );
        }
    }

    #[test]
    #[ignore = "uses the assembled block registry"]
    fn heads_override_the_base_only_from_above() {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        let id = |name| registry.default_block_state(name).unwrap();
        let note = registry.block_state(id(NOTE)).unwrap();
        for (above, below, expected) in [
            ("minecraft:air", "minecraft:gold_block", "bell"),
            ("minecraft:zombie_head", "minecraft:gold_block", "zombie"),
            ("minecraft:air", "minecraft:zombie_head", "harp"),
        ] {
            let v = Signals {
                registry: &registry,
                read: &|p| Some(id(if p[1] > 0 { above } else { below })),
                analog: &|_| Some(0),
                disabled: false,
            };
            let next = registry
                .block_state(v.note_shape([0; 3], note).unwrap())
                .unwrap();
            assert_eq!(prop(next, "instrument"), expected);
        }
    }
}
