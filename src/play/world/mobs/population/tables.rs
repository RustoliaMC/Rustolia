//! Pinned Overworld Biome.getAttributes() after applying the dimension
//! defaults. NaturalSpawner selects by weight in this exact order, even for
//! species the live simulation cannot create. Jungle chickens occur twice.

type Entry = (&'static str, i32, i32, i32);

const SHEEP: Entry = ("minecraft:sheep", 12, 4, 4);
const PIG: Entry = ("minecraft:pig", 10, 4, 4);
const CHICKEN: Entry = ("minecraft:chicken", 10, 4, 4);
const COW: Entry = ("minecraft:cow", 8, 4, 4);

/// The probability uses the noise biome. The creature list uses the
/// full-resolution biome. Group size is constant or uniform inclusive.
pub(in crate::play::world::mobs) fn creatures(biome: &str) -> (f32, &'static [Entry]) {
    let probability = match biome {
        "minecraft:badlands" | "minecraft:eroded_badlands" => 0.03,
        "minecraft:ice_spikes" | "minecraft:snowy_plains" => 0.07,
        "minecraft:wooded_badlands" => 0.04,
        _ => 0.1,
    };
    let entries: &[Entry] = match biome {
        "minecraft:badlands" | "minecraft:eroded_badlands" => {
            &[SHEEP, PIG, CHICKEN, COW, ("minecraft:armadillo", 6, 1, 2)]
        }
        "minecraft:bamboo_jungle" => &[
            SHEEP,
            PIG,
            CHICKEN,
            COW,
            CHICKEN,
            ("minecraft:parrot", 40, 1, 2),
            ("minecraft:panda", 80, 1, 2),
        ],
        "minecraft:beach" => &[("minecraft:turtle", 5, 2, 5)],
        "minecraft:birch_forest"
        | "minecraft:dark_forest"
        | "minecraft:old_growth_birch_forest" => &[SHEEP, PIG, CHICKEN, COW],
        "minecraft:cherry_grove" => &[
            ("minecraft:pig", 1, 1, 2),
            ("minecraft:rabbit", 2, 2, 6),
            ("minecraft:sheep", 2, 2, 4),
        ],
        "minecraft:dappled_forest" => &[
            SHEEP,
            PIG,
            CHICKEN,
            COW,
            ("minecraft:rabbit", 4, 2, 4),
            ("minecraft:fox", 4, 2, 4),
        ],
        "minecraft:deep_frozen_ocean" | "minecraft:frozen_ocean" => {
            &[("minecraft:polar_bear", 1, 1, 2)]
        }
        "minecraft:desert" => &[("minecraft:rabbit", 12, 2, 3), ("minecraft:camel", 1, 1, 1)],
        "minecraft:flower_forest" => &[SHEEP, PIG, CHICKEN, COW, ("minecraft:rabbit", 4, 2, 3)],
        "minecraft:forest" => &[SHEEP, PIG, CHICKEN, COW, ("minecraft:wolf", 5, 4, 4)],
        "minecraft:frozen_peaks" | "minecraft:jagged_peaks" => &[("minecraft:goat", 5, 1, 3)],
        "minecraft:grove" => &[
            ("minecraft:wolf", 1, 1, 1),
            ("minecraft:rabbit", 8, 2, 3),
            ("minecraft:fox", 4, 2, 4),
        ],
        "minecraft:ice_spikes" | "minecraft:snowy_plains" => &[
            ("minecraft:rabbit", 10, 2, 3),
            ("minecraft:polar_bear", 1, 1, 2),
        ],
        "minecraft:jungle" => &[
            SHEEP,
            PIG,
            CHICKEN,
            COW,
            CHICKEN,
            ("minecraft:parrot", 40, 1, 2),
            ("minecraft:panda", 1, 1, 2),
        ],
        "minecraft:mangrove_swamp" => &[("minecraft:frog", 10, 2, 5)],
        "minecraft:meadow" => &[
            ("minecraft:donkey", 1, 1, 2),
            ("minecraft:rabbit", 2, 2, 6),
            ("minecraft:sheep", 2, 2, 4),
        ],
        "minecraft:mushroom_fields" => &[("minecraft:mooshroom", 8, 4, 8)],
        "minecraft:old_growth_pine_taiga"
        | "minecraft:old_growth_spruce_taiga"
        | "minecraft:snowy_taiga"
        | "minecraft:taiga" => &[
            SHEEP,
            PIG,
            CHICKEN,
            COW,
            ("minecraft:wolf", 8, 4, 4),
            ("minecraft:rabbit", 4, 2, 3),
            ("minecraft:fox", 8, 2, 4),
        ],
        "minecraft:plains" | "minecraft:sunflower_plains" => &[
            SHEEP,
            PIG,
            CHICKEN,
            COW,
            ("minecraft:horse", 5, 2, 6),
            ("minecraft:donkey", 1, 1, 3),
        ],
        "minecraft:savanna" | "minecraft:windswept_savanna" => &[
            SHEEP,
            PIG,
            CHICKEN,
            COW,
            ("minecraft:horse", 1, 2, 6),
            ("minecraft:donkey", 1, 1, 1),
            ("minecraft:armadillo", 10, 2, 3),
        ],
        "minecraft:savanna_plateau" => &[
            SHEEP,
            PIG,
            CHICKEN,
            COW,
            ("minecraft:horse", 1, 2, 6),
            ("minecraft:donkey", 1, 1, 1),
            ("minecraft:armadillo", 10, 2, 3),
            ("minecraft:llama", 8, 4, 4),
            ("minecraft:wolf", 8, 4, 8),
        ],
        "minecraft:snowy_slopes" => &[("minecraft:rabbit", 4, 2, 3), ("minecraft:goat", 5, 1, 3)],
        "minecraft:sparse_jungle" => &[
            SHEEP,
            PIG,
            CHICKEN,
            COW,
            CHICKEN,
            ("minecraft:wolf", 8, 2, 4),
        ],
        "minecraft:swamp" => &[SHEEP, PIG, CHICKEN, COW, ("minecraft:frog", 10, 2, 5)],
        "minecraft:windswept_forest"
        | "minecraft:windswept_gravelly_hills"
        | "minecraft:windswept_hills" => &[SHEEP, PIG, CHICKEN, COW, ("minecraft:llama", 5, 4, 6)],
        "minecraft:wooded_badlands" => &[
            SHEEP,
            PIG,
            CHICKEN,
            COW,
            ("minecraft:armadillo", 6, 1, 2),
            ("minecraft:wolf", 2, 4, 8),
        ],
        _ => &[],
    };
    (probability, entries)
}

#[cfg(test)]
mod comparisons {
    use std::fmt::Write;

    #[test]
    #[ignore = "requires JDK 25 and assembled Canvas classes"]
    fn creature_tables_match_canvas() {
        let dir = tempfile::tempdir().unwrap();
        let trace = dir.path().join("creatures.tsv");
        let gradle = if cfg!(windows) {
            "gradlew.bat"
        } else {
            "./gradlew"
        };
        let output = std::process::Command::new(gradle)
            .args([
                "--quiet",
                "--no-configuration-cache",
                "--console=plain",
                "-I",
                "parity/terrain/creature_tables.gradle",
                ":canvas-server:rustoliaCreatureTables",
            ])
            .arg(format!("-PrustoliaTrace={}", trace.display()))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let rows = std::fs::read_to_string(trace).unwrap();
        let mut seen = std::collections::HashSet::new();
        let mut total = 0;
        for row in rows.lines() {
            let (biome, expected) = row.split_once('\t').unwrap();
            assert!(seen.insert(biome), "duplicate biome {biome}");
            let (chance, entries) = super::creatures(biome);
            let mut actual = chance.to_bits().to_string();
            for (id, weight, min, max) in entries {
                write!(actual, "\t{id},{weight},{min},{max}").unwrap();
            }
            assert_eq!(actual, expected, "{biome}");
            total += entries.len();
        }
        assert_eq!((seen.len(), total), (56, 171));
    }
}
