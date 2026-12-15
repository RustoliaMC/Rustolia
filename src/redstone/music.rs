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
        "copper_block" | "waxed_copper_block" => 16,
        "exposed_copper" | "waxed_exposed_copper" => 17,
        "oxidized_copper" | "waxed_oxidized_copper" => 18,
        "weathered_copper" | "waxed_weathered_copper" => 19,
        "clay" => 5,
        "gold_block" => 6,
        "packed_ice" => 8,
        "bone_block" => 9,
        "iron_block" => 10,
        "soul_sand" => 11,
        "pumpkin" | "carved_pumpkin" | "jack_o_lantern" => 12,
        "emerald_block" => 13,
        "hay_block" => 14,
        "glowstone" => 15,
        "sand" | "red_sand" | "gravel" => 2,
        "glass" | "sea_lantern" | "beacon" => 3,
        "stone" | "bedrock" | "bricks" | "obsidian" | "deepslate" | "netherrack" | "granite"
        | "diorite" | "andesite" => 1,
        n if n.ends_with("_wool") => 7,
        n if n.ends_with("_concrete_powder") => 2,
        n if n.ends_with("_glass") || n.ends_with("glass_pane") => 3,
        n if n.ends_with("stone")
            || n.ends_with("_bricks")
            || n.ends_with("_concrete")
            || n.ends_with("_ore") =>
        {
            1
        }
        n if n.ends_with("_planks")
            || n.ends_with("_log")
            || n.ends_with("_wood")
            || n.ends_with("_stem")
            || n.ends_with("_hyphae") =>
        {
            4
        }
        _ => 0,
    }
}

pub(crate) fn tune(registry: &RegistrySnapshot, state: &BlockState) -> u32 {
    let note = prop(state, "note").parse::<u8>().unwrap_or(0);
    change(registry, state, "note", &((note + 1) % 25).to_string())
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
