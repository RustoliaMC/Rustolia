use crate::chunk::BlockState;

/// Vanilla PoiTypes.bootstrap values. Unrecognized plugin types remain
/// readable and keep their original free_tickets without a guessed capacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoiType {
    pub id: &'static str,
    pub max_tickets: i32,
    pub valid_range: i32,
}

impl PoiType {
    pub fn get(id: &str) -> Option<Self> {
        let (name, max_tickets, valid_range) = match id.strip_prefix("minecraft:").unwrap_or(id) {
            "armorer" => ("minecraft:armorer", 1, 1),
            "butcher" => ("minecraft:butcher", 1, 1),
            "cartographer" => ("minecraft:cartographer", 1, 1),
            "cleric" => ("minecraft:cleric", 1, 1),
            "farmer" => ("minecraft:farmer", 1, 1),
            "fisherman" => ("minecraft:fisherman", 1, 1),
            "fletcher" => ("minecraft:fletcher", 1, 1),
            "leatherworker" => ("minecraft:leatherworker", 1, 1),
            "librarian" => ("minecraft:librarian", 1, 1),
            "mason" => ("minecraft:mason", 1, 1),
            "shepherd" => ("minecraft:shepherd", 1, 1),
            "toolsmith" => ("minecraft:toolsmith", 1, 1),
            "weaponsmith" => ("minecraft:weaponsmith", 1, 1),
            "home" => ("minecraft:home", 1, 1),
            "meeting" => ("minecraft:meeting", 32, 6),
            "beehive" => ("minecraft:beehive", 0, 1),
            "bee_nest" => ("minecraft:bee_nest", 0, 1),
            "nether_portal" => ("minecraft:nether_portal", 0, 1),
            "lodestone" => ("minecraft:lodestone", 0, 1),
            "test_instance" => ("minecraft:test_instance", 0, 1),
            "lightning_rod" => ("minecraft:lightning_rod", 0, 1),
            _ => return None,
        };
        Some(Self {
            id: name,
            max_tickets,
            valid_range,
        })
    }

    /// PoiManager.updateFromSection, skipping whole palettes before
    /// visiting any packed indices. The occupancy bit belongs to the bed
    /// itself and is independent of POI free_tickets.
    pub(crate) fn visit(
        chunk: &crate::chunk::ChunkData,
        tickets_only: bool,
        mut visit: impl FnMut([i32; 3], Self, bool),
    ) {
        for section in chunk.sections() {
            let Some(palette) = section.block_palette() else {
                continue;
            };
            let types: Vec<_> = palette
                .iter()
                .map(|state| {
                    let kind =
                        Self::for_block(state).filter(|k| !tickets_only || k.max_tickets > 0)?;
                    let occupied = kind.id == "minecraft:home"
                        && state.property("occupied").is_some_and(|p| *p == "true");
                    Some((kind, occupied))
                })
                .collect();
            if !types.iter().any(Option::is_some) {
                continue;
            }
            for i in 0..4096 {
                let Some((kind, occupied)) = section.block_index(i).and_then(|n| types[n]) else {
                    continue;
                };
                let index = i as i32;
                visit(
                    [
                        (chunk.pos().x << 4) + (index & 15),
                        (i32::from(section.y()) << 4) + (index >> 8),
                        (chunk.pos().z << 4) + ((index >> 4) & 15),
                    ],
                    kind,
                    occupied,
                );
            }
        }
    }

    pub fn for_block(state: &BlockState) -> Option<Self> {
        let name = state.name().to_string_lossy();
        let key = match name.strip_prefix("minecraft:").unwrap_or(&name) {
            "blast_furnace" => "armorer",
            "smoker" => "butcher",
            "cartography_table" => "cartographer",
            "brewing_stand" => "cleric",
            "composter" => "farmer",
            "barrel" => "fisherman",
            "fletching_table" => "fletcher",
            "cauldron" | "lava_cauldron" | "water_cauldron" | "powder_snow_cauldron" => {
                "leatherworker"
            }
            "lectern" => "librarian",
            "stonecutter" => "mason",
            "loom" => "shepherd",
            "smithing_table" => "toolsmith",
            "grindstone" => "weaponsmith",
            "bell" => "meeting",
            "beehive" => "beehive",
            "bee_nest" => "bee_nest",
            "nether_portal" => "nether_portal",
            "lodestone" => "lodestone",
            "test_instance_block" => "test_instance",
            "lightning_rod"
            | "exposed_lightning_rod"
            | "weathered_lightning_rod"
            | "oxidized_lightning_rod"
            | "waxed_lightning_rod"
            | "waxed_exposed_lightning_rod"
            | "waxed_weathered_lightning_rod"
            | "waxed_oxidized_lightning_rod" => "lightning_rod",
            "white_bed" | "orange_bed" | "magenta_bed" | "light_blue_bed" | "yellow_bed"
            | "lime_bed" | "pink_bed" | "gray_bed" | "light_gray_bed" | "cyan_bed"
            | "purple_bed" | "blue_bed" | "brown_bed" | "green_bed" | "red_bed" | "black_bed"
                if state
                    .property("part")
                    .is_some_and(|s| s.to_string_lossy() == "head") =>
            {
                "home"
            }
            _ => return None,
        };
        Self::get(key)
    }
}
