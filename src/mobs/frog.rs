//! Stored frog variant and Brain memories. Tongue, croaking and long-jump
//! poses refer to live entities or terrain and are rebuilt after loading.
use crate::nbt::{Compound, Tag};
use crate::protocol::invalid;
use crate::random::RandomSource;
use std::io;

#[derive(Clone, Debug)]
pub(crate) struct Frog {
    pub variant: &'static str,
    pub pregnant: bool,
    pub jump_cooldown: i32,
    pub pose: u8,
    pub tongue: Option<i32>,
    pub animation: u8,
    pub pace: f64,
    pub shore: Option<[f64; 3]>,
    pub launch: Option<([f64; 3], [f64; 3])>,
}

impl Default for Frog {
    fn default() -> Self {
        Self {
            variant: "minecraft:temperate",
            pregnant: false,
            jump_cooldown: 0,
            pose: 0,
            tongue: None,
            animation: 0,
            pace: 1.,
            shore: None,
            launch: None,
        }
    }
}

impl Frog {
    pub(crate) fn initialize(&mut self, biome: &str, random: &mut impl RandomSource) {
        // spawns_cold_variant_frogs and spawns_warm_variant_frogs.
        self.variant = match biome.strip_prefix("minecraft:") {
            Some(
                "desert" | "warm_ocean" | "jungle" | "sparse_jungle" | "bamboo_jungle" | "savanna"
                | "savanna_plateau" | "windswept_savanna" | "badlands" | "wooded_badlands"
                | "eroded_badlands" | "mangrove_swamp" | "nether_wastes" | "soul_sand_valley"
                | "basalt_deltas" | "crimson_forest" | "warped_forest",
            ) => "minecraft:warm",
            Some(
                "snowy_plains" | "ice_spikes" | "frozen_peaks" | "jagged_peaks" | "snowy_slopes"
                | "frozen_ocean" | "deep_frozen_ocean" | "grove" | "deep_dark" | "frozen_river"
                | "snowy_taiga" | "snowy_beach" | "the_end" | "end_highlands" | "end_midlands"
                | "small_end_islands" | "end_barrens",
            ) => "minecraft:cold",
            _ => "minecraft:temperate",
        };
        random.next_bounded(1);
        self.jump_cooldown = random.next_int_inclusive(100, 140);
    }

    fn memories(&self) -> Tag {
        let mut memories = Compound::new();
        if self.pregnant {
            memories.insert(
                "minecraft:is_pregnant",
                Tag::Compound(
                    [("value", Tag::Compound(Compound::new()))]
                        .into_iter()
                        .collect(),
                ),
            );
        }
        if self.jump_cooldown > 0 {
            memories.insert(
                "minecraft:long_jump_cooling_down",
                Tag::Compound(
                    [("value", Tag::Int(self.jump_cooldown))]
                        .into_iter()
                        .collect(),
                ),
            );
        }
        Tag::Compound(
            [("memories", Tag::Compound(memories))]
                .into_iter()
                .collect(),
        )
    }

    pub(super) fn save(&self, fields: &mut Compound) {
        fields.insert("variant", Tag::String(self.variant.into()));
        fields.insert("Brain", self.memories());
    }

    pub(super) fn load(&mut self, fields: &Compound) -> io::Result<()> {
        self.variant = match fields.get("variant") {
            None => "minecraft:temperate",
            Some(Tag::String(name)) => ["minecraft:temperate", "minecraft:warm", "minecraft:cold"]
                .into_iter()
                .find(|s| *name == *s)
                .ok_or_else(|| invalid("invalid frog variant"))?,
            _ => return Err(invalid("invalid frog variant")),
        };
        if let Some(brain) = fields.get("Brain") {
            let Tag::Compound(data) = brain else {
                return Err(invalid("invalid frog brain"));
            };
            let Some(Tag::Compound(memories)) = data.get("memories") else {
                return Err(invalid("invalid frog memories"));
            };
            self.pregnant = memories.get("minecraft:is_pregnant").is_some();
            if let Some(Tag::Compound(jump)) = memories.get("minecraft:long_jump_cooling_down") {
                let Some(&Tag::Int(ticks @ 1..=140)) = jump.get("value") else {
                    return Err(invalid("invalid frog jump cooldown"));
                };
                self.jump_cooldown = ticks;
            }
            if !super::saved::matches_brain(
                brain,
                &self.memories(),
                &["minecraft:is_pregnant", "minecraft:long_jump_cooling_down"],
            ) {
                return Err(invalid("unsupported frog memories"));
            }
        }
        Ok(())
    }
}
