//! Compare feature selection, Java draw counts and every mutated destination
//! chunk after each overlapping source. No checked-in world or registry data.
use flate2::Crc;
use rustolia::climate::BiomePreset;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::terrain::*;
use std::process::Command;
use std::sync::Arc;

fn generate(script: &str, task: &str) -> String {
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-PrustoliaOreTrace",
        "-PrustoliaDecorationTrace",
        "-PrustoliaVegetationTrace",
        "-PrustoliaWoodlandTrace",
        "-PrustoliaFrostTrace",
        "-PrustoliaCavernTrace",
        "-PrustoliaAquaticTrace",
        "-PrustoliaStalkTrace",
        "-PrustoliaNetherPatchTrace",
        "-PrustoliaNetherFeatureTrace",
        "-PrustoliaEndFeatureTrace",
        "-PrustoliaMonsterRoomTrace",
        "-I",
        script,
        task,
    ])
    .output()
    .expect("start Gradle wrapper");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn fixture(
    registry: &RegistrySnapshot,
    preset: BiomePreset,
    single: bool,
    stage: Stage,
    vegetation: Option<&str>,
    cx: i32,
    cz: i32,
) -> Vec<Arc<CarvedVolume>> {
    let common = stage != Stage::Ores;
    let (min_y, height, sections, names): (i32, i32, usize, &[&str]) = match preset {
        BiomePreset::End => (0, 128, 16, &["the_end"]),
        BiomePreset::Nether => (
            0,
            128,
            16,
            &[
                "nether_wastes",
                "basalt_deltas",
                "warped_forest",
                "soul_sand_valley",
            ],
        ),
        _ if common => (
            -64,
            384,
            24,
            &[
                "plains",
                "mangrove_swamp",
                "swamp",
                "frozen_peaks",
                "stony_peaks",
                "snowy_slopes",
                "lush_caves",
                "badlands",
                "dripstone_caves",
                "ice_spikes",
            ],
        ),
        _ => (
            -64,
            384,
            24,
            &[
                "plains",
                "lush_caves",
                "badlands",
                "stony_peaks",
                "dripstone_caves",
                "snowy_slopes",
            ],
        ),
    };
    let vegetation_names = vegetation.map(|s| {
        s.strip_prefix("BIOMES ")
            .unwrap()
            .split_ascii_whitespace()
            .map(|v| v.strip_prefix("minecraft:").unwrap())
            .collect::<Vec<_>>()
    });
    let names = vegetation_names
        .as_deref()
        .unwrap_or(if single { &names[..1] } else { names });
    let ids = names
        .iter()
        .map(|name| {
            registry
                .id("minecraft:worldgen/biome", &format!("minecraft:{name}"))
                .unwrap()
        })
        .collect::<Vec<_>>();
    let [air, cave, water, stone, deep, tuff, end, basalt, nether] = [
        "air",
        "cave_air",
        "water",
        "stone",
        "deepslate",
        "tuff",
        "end_stone",
        "basalt",
        "netherrack",
    ]
    .map(|name| {
        registry
            .default_block_state(&format!("minecraft:{name}"))
            .unwrap()
    });
    let [bedrock, soul_soil, soul_sand, warped, crimson, blackstone] = [
        "bedrock",
        "soul_soil",
        "soul_sand",
        "warped_nylium",
        "crimson_nylium",
        "blackstone",
    ]
    .map(|name| {
        registry
            .default_block_state(&format!("minecraft:{name}"))
            .unwrap()
    });
    let [dirt, mud, snow, grass, sand] =
        ["dirt", "mud", "snow_block", "grass_block", "sand"].map(|name| {
            registry
                .default_block_state(&format!("minecraft:{name}"))
                .unwrap()
        });
    let nether_patches = matches!(stage, Stage::NetherPatches | Stage::NetherFeatures);
    let stalks = stage == Stage::Stalks || nether_patches;
    let aquatic = stage == Stage::Aquatic || stalks;
    let caverns = stage == Stage::Caverns || aquatic;
    let frost = stage == Stage::Frost || caverns;
    let lava = registry.default_block_state("minecraft:lava").unwrap();
    let shallow = aquatic && min_y < 0 && names.len() == 1 && names[0] != "plains";
    let flows = ["4", "8"].map(|level| {
        registry
            .block_state_id("minecraft:water", &[("level", level)])
            .unwrap()
    });
    let magma = registry
        .default_block_state("minecraft:magma_block")
        .unwrap();
    let lake = caverns && vegetation == Some("BIOMES minecraft:plains");
    let submerged = caverns && vegetation == Some("BIOMES minecraft:river");
    let ocean = frost
        && matches!(
            vegetation,
            Some("BIOMES minecraft:frozen_ocean" | "BIOMES minecraft:deep_frozen_ocean")
        );
    let spikes = frost && vegetation == Some("BIOMES minecraft:ice_spikes");
    let uplands = frost
        && matches!(
            vegetation,
            Some("BIOMES minecraft:taiga" | "BIOMES minecraft:windswept_forest")
        );
    let packed = registry
        .default_block_state("minecraft:packed_ice")
        .unwrap();
    let grove = vegetation == Some("BIOMES minecraft:grove");
    let powder = registry
        .default_block_state("minecraft:powder_snow")
        .unwrap();
    let mut result = vec![];
    for cz in cz - 2..=cz + 2 {
        for cx in cx - 2..=cx + 2 {
            let mut biomes = vec![[0; 64]; sections];
            for (section, data) in biomes.iter_mut().enumerate() {
                for (i, cell) in data.iter_mut().enumerate() {
                    let x = cx * 4 + (i as i32 & 3);
                    let z = cz * 4 + (i as i32 >> 2 & 3);
                    let y = (min_y >> 2) + section as i32 * 4 + (i as i32 >> 4);
                    *cell = ids[(x * 7 + y * 5 + z).rem_euclid(ids.len() as i32) as usize];
                }
            }
            let mut states = Vec::with_capacity(height as usize * 256);
            for z in cz * 16..cz * 16 + 16 {
                for x in cx * 16..cx * 16 + 16 {
                    let top = if min_y < 0 {
                        76 + (x * 13 - z * 17).rem_euclid(205)
                    } else {
                        119
                    };
                    let region = (x + z).rem_euclid(7);
                    for y in min_y..min_y + height {
                        let value = (x * 3 - z * 7 + y * 5).rem_euclid(53);
                        if stage == Stage::MonsterRooms {
                            states.push(match y {
                                64.. => air,
                                63 => grass,
                                _ if (x + 7 * z + 3 * y).rem_euclid(101) == 0 => bedrock,
                                _ if y.rem_euclid(7) < 2 && (x + 5 * z).rem_euclid(23) == 0 => cave,
                                _ if y.rem_euclid(7) == 5 && (x - 3 * z).rem_euclid(19) == 0 => {
                                    water
                                }
                                ..0 => deep,
                                _ => stone,
                            });
                            continue;
                        }
                        if stage == Stage::EndFeatures && preset == BiomePreset::End {
                            let end_top = if x > 29_990_000 {
                                126
                            } else {
                                63 + (3 * x - 5 * z).rem_euclid(9)
                            };
                            states.push(if names == ["small_end_islands"] || y >= end_top {
                                air
                            } else {
                                end
                            });
                            continue;
                        }
                        if nether_patches && preset == BiomePreset::Nether {
                            let layer = y.rem_euclid(19);
                            let band = (x * 3 - z * 7 + y / 19).rem_euclid(29);
                            states.push(match layer {
                                _ if !(2..126).contains(&y) => bedrock,
                                0..=5 | 18 if band < 3 => basalt,
                                0..=5 | 18 => nether,
                                6 => match band {
                                    0..=4 => soul_soil,
                                    5..=8 => nether,
                                    9..=10 => soul_sand,
                                    11..=19 => warped,
                                    _ => crimson,
                                },
                                7..=9 if band == 0 => lava,
                                7 if band == 1 => water,
                                _ if band == 2 => blackstone,
                                _ if band % 4 == 0 => cave,
                                _ => air,
                            });
                            continue;
                        }
                        if shallow && stalks {
                            let k = (x + 7 * z).rem_euclid(37);
                            states.push(if y > 63 {
                                if y == 64 && k == 4 {
                                    lava
                                } else if matches!((y, k), (64, 9) | (67, 17) | (72, 19)) {
                                    stone
                                } else {
                                    air
                                }
                            } else if y == 63 {
                                if (x + z).rem_euclid(11) == 1 {
                                    if x & 1 == 0 { water } else { flows[0] }
                                } else if matches!(names[0], "desert" | "badlands") {
                                    sand
                                } else {
                                    grass
                                }
                            } else if y < 0 {
                                deep
                            } else if y < 59 {
                                stone
                            } else {
                                dirt
                            });
                            continue;
                        }
                        if shallow {
                            let bed = 42 + (x + 2 * z).rem_euclid(20);
                            states.push(if y > 62 {
                                air
                            } else if y > bed && y <= bed + 2 && (3 * x - z + y).rem_euclid(7) == 0
                            {
                                flows[(x & 1) as usize]
                            } else if y > bed {
                                water
                            } else if y == bed {
                                if (x + 7 * z).rem_euclid(19) == 0 {
                                    magma
                                } else {
                                    sand
                                }
                            } else if y < 0 {
                                deep
                            } else {
                                stone
                            });
                            continue;
                        }
                        if lake {
                            states.push(match y {
                                64.. => air,
                                63 => grass,
                                0.. => stone,
                                _ => deep,
                            });
                            continue;
                        }
                        if submerged && (-47..=-12).contains(&y) {
                            states.push(if (x - 10).abs() <= 2 && (z - 8).abs() <= 2 {
                                deep
                            } else {
                                water
                            });
                            continue;
                        }
                        if ocean && y >= 28 {
                            states.push(if y > 62 {
                                air
                            } else if (x + z * 3).rem_euclid(11) == 1 {
                                packed
                            } else {
                                water
                            });
                            continue;
                        }
                        if spikes && y >= 63 {
                            states.push(if y == 63 { snow } else { air });
                            continue;
                        }
                        if uplands && y >= 60 {
                            let top = 115 + (x + z).rem_euclid(90);
                            states.push(if y > top {
                                air
                            } else if y == top {
                                grass
                            } else {
                                stone
                            });
                            continue;
                        }
                        if vegetation.is_some() && min_y < 0 && y >= 58 {
                            let region = (x + z).rem_euclid(13);
                            states.push(match y {
                                65.. => air,
                                64 if grove => {
                                    if region < 4 {
                                        powder
                                    } else {
                                        air
                                    }
                                }
                                63 if grove => snow,
                                63.. if region < 2 => water,
                                64 => air,
                                63 if region == 2 => sand,
                                63 => grass,
                                _ => dirt,
                            });
                            continue;
                        }
                        if common && min_y < 0 && y >= 57 {
                            states.push(match y {
                                65.. => air,
                                58.. if region == 6 => snow,
                                62.. if region < 5 => water,
                                62.. | 59 | 57 => air,
                                _ if region < 5 => dirt,
                                _ => mud,
                            });
                            continue;
                        }
                        let block = match () {
                            _ if y >= top => air,
                            _ if value == 0 => cave,
                            _ if value == 7 => water,
                            _ if min_y < 0 && value % 5 == 0 => tuff,
                            _ if y < 0 => deep,
                            _ if min_y < 0 => stone,
                            _ if preset == BiomePreset::End => end,
                            _ if value % 5 == 0 => basalt,
                            _ => nether,
                        };
                        states.push(block);
                    }
                }
            }
            let updates = vec![false; states.len()];
            result.push(Arc::new(CarvedVolume {
                biomes,
                cells: SurfaceChunk { states, updates },
            }));
        }
    }
    result
}

fn checksum(states: &[u32]) -> u32 {
    let mut crc = Crc::new();
    let mut bytes = [0; 4096];
    for part in states.as_chunks::<1024>().0 {
        for (id, buf) in part.iter().zip(bytes.as_chunks_mut::<4>().0) {
            buf.copy_from_slice(&id.to_le_bytes());
        }
        crc.update(&bytes);
    }
    assert!(states.len().is_multiple_of(1024));
    crc.sum()
}

fn window(grid: &mut [CarvedVolume], center: usize) -> [DecorationChunk<'_>; 9] {
    let mut chunks = grid[center - 6..=center + 6]
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| i % 5 < 3)
        .map(|(_, volume)| volume.as_decoration_chunk());
    std::array::from_fn(|_| chunks.next().unwrap())
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn ore_placements_match_canvas_across_chunk_boundaries() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        generate(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
        );
    }
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    check_placements(&registry, Stage::Ores);
    check_placements(&registry, Stage::Mixed);
    check_placements(&registry, Stage::Vegetation);
    check_placements(&registry, Stage::Woodlands);
    check_placements(&registry, Stage::Frost);
    check_placements(&registry, Stage::Caverns);
    check_placements(&registry, Stage::Aquatic);
    check_placements(&registry, Stage::Stalks);
    check_placements(&registry, Stage::NetherPatches);
    check_placements(&registry, Stage::NetherFeatures);
    check_placements(&registry, Stage::EndFeatures);
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn monster_rooms_match_canvas_across_chunk_boundaries() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        generate(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
        );
    }
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    check_placements(&registry, Stage::MonsterRooms);
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Stage {
    Ores,
    Mixed,
    Vegetation,
    Woodlands,
    Frost,
    Caverns,
    Aquatic,
    Stalks,
    NetherPatches,
    NetherFeatures,
    EndFeatures,
    MonsterRooms,
}

fn check_placements(registry: &RegistrySnapshot, stage: Stage) {
    let common = stage != Stage::Ores;
    let nether_patches = matches!(stage, Stage::NetherPatches | Stage::NetherFeatures);
    let stalks = stage == Stage::Stalks || nether_patches;
    let aquatic = stage == Stage::Aquatic || stalks;
    let caverns = stage == Stage::Caverns || aquatic;
    let frost = stage == Stage::Frost || caverns;
    let woodlands = stage == Stage::Woodlands || frost;
    let end_features = stage == Stage::EndFeatures;
    let rooms = stage == Stage::MonsterRooms;
    let vegetation = stage == Stage::Vegetation || woodlands || end_features || rooms;
    let trace = if rooms {
        let trace = generate(
            "parity/terrain/monster_rooms.gradle",
            ":canvas-server:rustoliaMonsterRoomDump",
        );
        assert_eq!(
            trace
                .lines()
                .filter(|l| *l == "MONSTER_ROOMS minecraft:monster_room")
                .count(),
            7
        );
        assert_eq!(
            trace
                .lines()
                .filter(|l| *l == "MONSTER_ROOMS minecraft:monster_room_deep")
                .count(),
            15
        );
        assert_eq!(trace.matches(" R,").count(), 70);
        reject_invalid_rooms(registry);
        trace
    } else if end_features {
        let trace = generate(
            "parity/terrain/end_features.gradle",
            ":canvas-server:rustoliaEndFeatureDump",
        );
        reject_invalid_end(registry);
        let mut successes = std::collections::BTreeMap::new();
        for name in trace
            .lines()
            .filter_map(|s| s.strip_prefix("END_FEATURES "))
        {
            *successes.entry(name).or_insert(0) += 1;
        }
        assert_eq!(
            successes,
            std::collections::BTreeMap::from([
                ("minecraft:chorus_plant", 32),
                ("minecraft:end_gateway_return", 4),
                ("minecraft:end_island_decorated", 4),
                ("minecraft:end_platform", 1),
                ("minecraft:end_spike", 92)
            ])
        );
        assert_eq!(trace.matches(" C,").count(), 17);
        trace
    } else if nether_patches {
        let (script, task, marker, total, kinds) = if stage == Stage::NetherFeatures {
            (
                "parity/terrain/nether_features.gradle",
                ":canvas-server:rustoliaNetherFeatureDump",
                "NETHER_FEATURES ",
                235,
                8,
            )
        } else {
            (
                "parity/terrain/nether_patches.gradle",
                ":canvas-server:rustoliaNetherPatchDump",
                "NETHER_PATCHES ",
                448,
                12,
            )
        };
        let trace = generate(script, task);
        reject_invalid_nether(registry, stage);
        let matches = trace
            .lines()
            .filter_map(|s| s.strip_prefix(marker))
            .collect::<Vec<_>>();
        assert_eq!(matches.len(), total);
        assert_eq!(
            matches
                .into_iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            kinds
        );
        trace
    } else if stalks {
        let trace = generate(
            "parity/terrain/stalks.gradle",
            ":canvas-server:rustoliaStalkDump",
        );
        let matches = trace
            .lines()
            .filter_map(|s| s.strip_prefix("STALKS "))
            .collect::<Vec<_>>();
        assert_eq!(matches.len(), 73);
        assert_eq!(
            matches
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            8
        );
        trace
    } else if aquatic {
        let trace = generate(
            "parity/terrain/aquatic.gradle",
            ":canvas-server:rustoliaAquaticDump",
        );
        reject_invalid_aquatic(registry);
        let successes = trace
            .lines()
            .filter_map(|line| line.strip_prefix("AQUATIC "))
            .collect::<Vec<_>>();
        assert_eq!(successes.len(), 163);
        assert_eq!(
            successes
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            12
        );
        trace
    } else if caverns {
        generate(
            "parity/terrain/caverns.gradle",
            ":canvas-server:rustoliaCavernDump",
        )
    } else if frost {
        generate(
            "parity/terrain/frost.gradle",
            ":canvas-server:rustoliaFrostDump",
        )
    } else if woodlands {
        generate(
            "parity/terrain/woodlands.gradle",
            ":canvas-server:rustoliaWoodlandDump",
        )
    } else if vegetation {
        generate(
            "parity/terrain/vegetation.gradle",
            ":canvas-server:rustoliaVegetationDump",
        )
    } else if common {
        generate(
            "parity/terrain/decorations.gradle",
            ":canvas-server:rustoliaDecorationDump",
        )
    } else {
        let trace = generate(
            "parity/terrain/ores.gradle",
            ":canvas-server:rustoliaOreDump",
        );
        reject_invalid_snapshots(registry);
        trace
    };
    let mut room_counts = std::collections::BTreeMap::new();
    let mut roof_plants = 0;
    let mut end_above_noise = false;
    let mut end_spills = 0;
    let mut lines = trace
        .lines()
        .filter(|s| s.starts_with("GRID ") || s.starts_with("SOURCE ") || s.starts_with("BIOMES "));
    for (name, preset) in [
        ("overworld", BiomePreset::Overworld),
        ("nether", BiomePreset::Nether),
        ("end", BiomePreset::End),
    ] {
        let mut cases = vec![
            (0, 0, 0),
            (-123456789, -115, 16),
            (i64::MAX, 1874995, -1874995),
        ];
        if rooms {
            if preset != BiomePreset::Overworld {
                continue;
            }
            cases.extend([(0, 0, 0), (7821, 17, -31)]);
        } else if end_features {
            if preset != BiomePreset::End {
                continue;
            }
            cases.clear();
            for x in [-2, 0, 2] {
                for z in [-2, 2] {
                    cases.push((0, x, z));
                }
            }
            cases.extend([
                (0, 2, 0),
                (0, 6, 0),
                (-123456789, -2, 0),
                (i64::MAX, 2, 0),
                (0, -188, 62),
                (-123456789, -129, 89),
                (i64::MAX, -178, 63),
                (0, 26, 60),
                (-123456789, 57, 60),
                (i64::MAX, 241, 60),
                (0, 1874995, -1874995),
                (0, -47, 62),
            ]);
        } else if nether_patches {
            if preset == BiomePreset::Nether {
                cases
                    .extend((0..15).map(|i| (-21917 + 61 * i64::from(i), 51 - i * 7, i * 13 - 91)));
            }
        } else if stalks && preset == BiomePreset::Overworld {
            cases.extend((0..12).map(|i| (-9655 + 89 * i64::from(i), 21 - 7 * i, 11 * i - 13)));
        } else if aquatic && preset == BiomePreset::Overworld {
            cases.extend((0..12).map(|i| (-96215 + 77 * i64::from(i), 20 - 7 * i, 11 * i - 13)));
        } else if caverns && preset == BiomePreset::Overworld {
            cases.extend([9, 64, 195, 505, 12, 15, 100, 12].map(|seed| (seed, 0, 0)));
        } else if frost && preset == BiomePreset::Overworld {
            cases.extend([13, 56, 85, 9934].map(|seed| (seed, 0, 0)));
            cases.extend((0..8).map(|i| (-92779 + 77 * i64::from(i), 200 - 41 * i, 70 * i - 33)));
        } else if vegetation && preset == BiomePreset::Overworld {
            cases.extend([
                (74539, 7, 11),
                (i64::MIN, -28, 19),
                (999333, 1874998, -1874998),
                (12341, -3, -8),
                (23452, 19, 1),
                (-23456, -93, 0),
            ]);
        }
        if stage == Stage::Woodlands && preset == BiomePreset::Overworld {
            cases.extend([(495, 0, 0), (1847, 0, 0), (1943, 0, 0)]);
            cases.extend((0..9).map(|i| (-129719 + 113 * i64::from(i), 19 - 37 * i, 17 * i - 4)));
        }
        for (seed, cx, cz) in cases {
            assert_eq!(
                lines.next().unwrap(),
                format!("GRID minecraft:{name} {seed} {cx} {cz}")
            );
            let ores = (!common)
                .then(|| OreDecorator::load(VANILLA_ORES, registry, preset, seed).unwrap());
            let mixed = common.then(|| {
                if rooms {
                    TerrainDecorator::load_monster_rooms(
                        VANILLA_MONSTER_ROOMS,
                        registry,
                        preset,
                        seed,
                    )
                    .unwrap()
                } else if end_features {
                    TerrainDecorator::load_end_features(
                        VANILLA_END_FEATURES,
                        registry,
                        preset,
                        seed,
                    )
                    .unwrap()
                } else if stage == Stage::NetherFeatures {
                    TerrainDecorator::load_nether_features(
                        VANILLA_NETHER_FEATURES,
                        registry,
                        preset,
                        seed,
                    )
                    .unwrap()
                } else if nether_patches {
                    TerrainDecorator::load_nether_patches(
                        VANILLA_NETHER_PATCHES,
                        registry,
                        preset,
                        seed,
                    )
                    .unwrap()
                } else if stalks {
                    TerrainDecorator::load_stalks(VANILLA_STALKS, registry, preset, seed).unwrap()
                } else if aquatic {
                    TerrainDecorator::load_aquatic(VANILLA_AQUATIC, registry, preset, seed).unwrap()
                } else if caverns {
                    TerrainDecorator::load_caverns(VANILLA_CAVERNS, registry, preset, seed).unwrap()
                } else if frost {
                    TerrainDecorator::load_frost(VANILLA_FROST, registry, preset, seed).unwrap()
                } else if woodlands {
                    TerrainDecorator::load_woodlands(VANILLA_WOODLANDS, registry, preset, seed)
                        .unwrap()
                } else if vegetation {
                    TerrainDecorator::load_vegetation(VANILLA_VEGETATION, registry, preset, seed)
                        .unwrap()
                } else {
                    TerrainDecorator::load(VANILLA_DECORATIONS, registry, preset, seed).unwrap()
                }
            });
            let base = fixture(
                registry,
                preset,
                seed == i64::MAX,
                stage,
                vegetation.then(|| lines.next().unwrap()),
                cx,
                cz,
            );
            let mut grid = base.iter().map(|v| v.as_ref().clone()).collect::<Vec<_>>();
            let mut ticks = Vec::new();
            let mut block_ticks = Vec::new();
            let mut posts = Vec::new();
            let mut nests = Vec::new();
            let mut gateways = Vec::new();
            let mut room_entities = Vec::new();
            let mut crystals = Vec::new();
            let mut writes = 0;
            let mut spills = 0;
            for z in cz - 1..=cz + 1 {
                for x in cx - 1..=cx + 1 {
                    let center = ((z - cz + 2) * 5 + x - cx + 2) as usize;
                    let mut chunks = window(&mut grid, center);
                    let result = match &mixed {
                        Some(d) => d.decorate(x, z, &mut chunks).unwrap(),
                        None => DecorationReport {
                            stats: ores.as_ref().unwrap().decorate(x, z, &mut chunks).unwrap(),
                            ..Default::default()
                        },
                    };
                    let stats = result.stats;
                    writes += stats.blocks;
                    spills += stats.neighbor_blocks;
                    let mut row = format!(
                        "SOURCE {x} {z} {} {} {}",
                        stats.active, stats.successful, stats.random_draws
                    );
                    for chunk in chunks {
                        row.push_str(&format!(" {}", checksum(&chunk.cells.states)));
                    }
                    for tick in result.fluid_ticks {
                        let [px, py, pz] = tick.pos;
                        row.push_str(&format!(" T,{px},{py},{pz},{}", tick.state));
                        if px >> 4 == cx && pz >> 4 == cz {
                            ticks.push(tick);
                        }
                    }
                    for tick in result.block_ticks {
                        let [px, py, pz] = tick.pos;
                        row.push_str(&format!(
                            " K,{px},{py},{pz},{},{},{}",
                            tick.id, tick.delay, tick.priority
                        ));
                        if px >> 4 == cx && pz >> 4 == cz {
                            block_ticks.push(tick);
                        }
                    }
                    for [px, py, pz] in result.post_processing {
                        row.push_str(&format!(" P,{px},{py},{pz}"));
                        if px >> 4 == cx && pz >> 4 == cz {
                            posts.push([px, py, pz]);
                        }
                    }
                    for nest in result.nests {
                        use rustolia::nbt::{Tag, write_network};
                        use std::fmt::Write;
                        row.push_str(" B,");
                        for byte in write_network(&Tag::Compound(nest.to_nbt())).unwrap() {
                            write!(row, "{byte:02x}").unwrap();
                        }
                        if nest.pos[0] >> 4 == cx && nest.pos[2] >> 4 == cz {
                            nests.push(nest);
                        }
                    }
                    for gateway in result.gateways {
                        use rustolia::nbt::{Tag, write_network};
                        use std::fmt::Write;
                        row.push_str(" G,");
                        for byte in write_network(&Tag::Compound(gateway.to_nbt())).unwrap() {
                            write!(row, "{byte:02x}").unwrap();
                        }
                        if gateway.pos[0] >> 4 == cx && gateway.pos[2] >> 4 == cz {
                            gateways.push(gateway);
                        }
                    }
                    for crystal in result.crystals {
                        let [px, py, pz] = crystal.pos;
                        row.push_str(&format!(" C,{px},{py},{pz},{}", crystal.yaw_bits));
                        if px >> 4 == cx && pz >> 4 == cz {
                            crystals.push(crystal);
                        }
                    }
                    for entity in result.room_entities {
                        use rustolia::nbt::{Tag, write_network};
                        use std::fmt::Write;
                        let kind = if let Some(Tag::Compound(spawn)) = entity.data.get("SpawnData")
                        {
                            let Some(Tag::Compound(mob)) = spawn.get("entity") else {
                                panic!("missing dungeon spawner entity")
                            };
                            let Some(Tag::String(id)) = mob.get("id") else {
                                panic!("missing dungeon mob ID")
                            };
                            id.to_string_lossy()
                        } else {
                            entity.block.clone()
                        };
                        *room_counts.entry(kind).or_insert(0) += 1;
                        row.push_str(" R,");
                        for byte in write_network(&Tag::Compound(entity.data.clone())).unwrap() {
                            write!(row, "{byte:02x}").unwrap();
                        }
                        if entity.pos[0] >> 4 == cx && entity.pos[2] >> 4 == cz {
                            room_entities.push(entity);
                        }
                    }
                    assert_eq!(
                        lines.next().unwrap(),
                        row,
                        "{name} seed {seed}, stage {stage:?}"
                    );
                }
            }
            if end_features {
                end_spills += spills;
            } else {
                assert_eq!(writes > 0, preset != BiomePreset::End);
                assert_eq!(spills > 0, preset != BiomePreset::End);
            }
            let mut loads = 0;
            let load = |x, z| {
                loads += 1;
                Ok(Arc::clone(&base[((z - cz + 2) * 5 + x - cx + 2) as usize]))
            };
            let target = if let Some(decorator) = &mixed {
                let result = if woodlands {
                    let (result, entities) =
                        decorator.decorate_woodland_target(cx, cz, load).unwrap();
                    assert_eq!(entities, nests);
                    result
                } else {
                    decorator.decorate_target(cx, cz, load).unwrap()
                };
                assert_eq!(result.gateways, gateways);
                assert_eq!(result.room_entities, room_entities);
                assert_eq!(result.crystals, crystals);
                assert_eq!(result.fluid_ticks, ticks);
                assert_eq!(result.post_processing, posts);
                assert_eq!(result.block_ticks, block_ticks);
                result.volume
            } else {
                ores.unwrap().decorate_target(cx, cz, load).unwrap()
            };
            assert_eq!(
                loads,
                if preset == BiomePreset::End && !end_features {
                    1
                } else {
                    25
                }
            );
            assert_eq!(target.cells.states, grid[12].cells.states);
            if end_features {
                assert_eq!(target.cells.updates, vec![false; 256 * 256]);
                end_above_noise |= grid.iter().any(|chunk| {
                    chunk
                        .cells
                        .states
                        .as_chunks::<256>()
                        .0
                        .iter()
                        .any(|c| c[128] != 0)
                });
            } else if nether_patches && preset == BiomePreset::Nether {
                assert_eq!(target.cells.updates.len(), 256 * 256);
                assert!(!target.cells.updates.contains(&true));
                for chunk in &grid {
                    for column in chunk.cells.states.as_chunks::<256>().0 {
                        if column[128] != 0 {
                            let name = &registry.block_state(column[128]).unwrap().name;
                            assert!(matches!(
                                name.as_str(),
                                "minecraft:brown_mushroom" | "minecraft:red_mushroom"
                            ));
                            roof_plants += 1;
                        }
                    }
                }
            } else {
                assert_eq!(target.cells.updates, base[12].cells.updates);
            }
            assert_eq!(target.biomes, base[12].biomes);
            if !common && preset == BiomePreset::Overworld {
                for variant in [BiomePreset::Amplified, BiomePreset::LargeBiomes] {
                    let other = OreDecorator::load(VANILLA_ORES, registry, variant, seed).unwrap();
                    let target = other
                        .decorate_target(cx, cz, |x, z| {
                            Ok(Arc::clone(&base[((z - cz + 2) * 5 + x - cx + 2) as usize]))
                        })
                        .unwrap();
                    assert_eq!(target.cells.states, grid[12].cells.states);
                }
            }
        }
    }
    assert_eq!(lines.next(), None);
    if rooms {
        assert_eq!(
            room_counts,
            std::collections::BTreeMap::from([
                ("minecraft:chest".into(), 45),
                ("minecraft:skeleton".into(), 4),
                ("minecraft:spider".into(), 5),
                ("minecraft:zombie".into(), 16),
            ])
        );
    }
    if end_features {
        assert!(end_above_noise);
        assert!(end_spills > 0);
    }
    if nether_patches {
        assert!(roof_plants > 0);
    }
}

fn reject_invalid_snapshots(registry: &RegistrySnapshot) {
    let raw = std::fs::read(VANILLA_ORES).unwrap();
    let read = |bytes: &[u8]| OreDecorator::from_bytes(bytes, registry, BiomePreset::Overworld, 1);
    let mut corrupt = raw.clone();
    corrupt[18] ^= 1;
    assert!(read(&corrupt).is_err());
    assert!(read(&raw[..16]).is_err());

    let original: serde_json::Value = serde_json::from_slice(&raw[16..raw.len() - 4]).unwrap();
    for (field, value) in [
        (
            "/minecraft:overworld/0/definition/size",
            serde_json::json!(65),
        ),
        (
            "/minecraft:overworld/0/placement/0/count",
            serde_json::json!(-1),
        ),
        (
            "/minecraft:overworld/0/definition/targets/0/target/predicate_type",
            serde_json::json!("minecraft:unknown"),
        ),
        ("/minecraft:overworld/1/index", serde_json::json!(0)),
    ] {
        let mut json = original.clone();
        *json.pointer_mut(field).unwrap() = value;
        let mut bytes = raw[..16].to_vec();
        serde_json::to_writer(&mut bytes, &json).unwrap();
        let mut crc = Crc::new();
        crc.update(&bytes);
        bytes.extend(crc.sum().to_be_bytes());
        assert!(read(&bytes).is_err(), "accepted malformed field {field}");
    }
}

fn reject_invalid_aquatic(registry: &RegistrySnapshot) {
    let raw = std::fs::read(VANILLA_AQUATIC).unwrap();
    let read = |bytes: &[u8]| {
        TerrainDecorator::from_aquatic_bytes(bytes, registry, BiomePreset::Overworld, 1)
    };
    assert!(read(&std::fs::read(VANILLA_CAVERNS).unwrap()).is_err());
    let original: serde_json::Value = serde_json::from_slice(&raw[16..raw.len() - 4]).unwrap();
    for (path, invalid) in [
        ("/pickle_support/0", serde_json::json!(-1)),
        ("/tags/minecraft:corals", serde_json::json!([])),
        (
            "/coral/minecraft:coral~1block_decoration/features/1/feature/to_place/direction",
            serde_json::json!("south"),
        ),
    ] {
        let mut data = original.clone();
        *data.pointer_mut(path).unwrap() = invalid;
        let mut bytes = raw[..16].to_vec();
        serde_json::to_writer(&mut bytes, &data).unwrap();
        let mut crc = Crc::new();
        crc.update(&bytes);
        bytes.extend(crc.sum().to_be_bytes());
        assert!(read(&bytes).is_err(), "accepted invalid field {path}");
    }
}

fn reject_invalid_nether(registry: &RegistrySnapshot, stage: Stage) {
    let features = stage == Stage::NetherFeatures;
    let (file, older, count) = if features {
        (VANILLA_NETHER_FEATURES, VANILLA_NETHER_PATCHES, 37)
    } else {
        (VANILLA_NETHER_PATCHES, VANILLA_STALKS, 29)
    };
    let raw = std::fs::read(file).unwrap();
    let read = |bytes: &[u8]| {
        if features {
            TerrainDecorator::from_nether_feature_bytes(bytes, registry, BiomePreset::Nether, 1)
        } else {
            TerrainDecorator::from_nether_patch_bytes(bytes, registry, BiomePreset::Nether, 1)
        }
    };
    assert!(read(&std::fs::read(older).unwrap()).is_err());
    let original: serde_json::Value = serde_json::from_slice(&raw[16..raw.len() - 4]).unwrap();
    assert_eq!(
        original["minecraft:nether"].as_array().unwrap().len(),
        count
    );
    let edits = if features {
        vec![
            ("delta", "/placement/0/count", serde_json::json!(5000)),
            (
                "warped_fungi",
                "/definition/replaceable_blocks/blocks/0",
                serde_json::json!("minecraft:invalid"),
            ),
            (
                "crimson_fungi",
                "/definition/valid_base_block",
                serde_json::json!("minecraft:warped_nylium"),
            ),
            (
                "large_basalt_columns",
                "/definition/features/0/data/feature/column_count",
                serde_json::json!(200),
            ),
            (
                "basalt_pillar",
                "/definition/features/1/feature/chance_to_continue",
                serde_json::json!(1),
            ),
            (
                "weeping_vines",
                "/definition/features/1/feature/layers/1/provider/values/max_inclusive",
                serde_json::json!(26),
            ),
            (
                "twisting_vines",
                "/placement/8/max_steps",
                serde_json::json!(1000000),
            ),
        ]
    } else {
        vec![
            (
                "glowstone",
                "/definition/attempts",
                serde_json::json!(2000000000),
            ),
            (
                "basalt_blobs",
                "/definition/radius/max_inclusive",
                serde_json::json!(16),
            ),
            (
                "nether_sprouts",
                "/placement/0/count",
                serde_json::json!(-1),
            ),
            (
                "patch_crimson_roots",
                "/placement/0/height/max_inclusive/below_top",
                serde_json::json!(2),
            ),
        ]
    };
    for (key, path, bad) in edits {
        let mut data = original.clone();
        let row = data["minecraft:nether"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["name"] == format!("minecraft:{key}"))
            .unwrap();
        *row.pointer_mut(path).unwrap() = bad;
        let mut bytes = raw[..16].to_vec();
        serde_json::to_writer(&mut bytes, &data).unwrap();
        let mut crc = Crc::new();
        crc.update(&bytes);
        bytes.extend(crc.sum().to_be_bytes());
        assert!(read(&bytes).is_err(), "accepted invalid {key} {path}");
    }
}

fn reject_invalid_end(registry: &RegistrySnapshot) {
    let raw = std::fs::read(VANILLA_END_FEATURES).unwrap();
    let read = |bytes: &[u8]| {
        TerrainDecorator::from_end_feature_bytes(bytes, registry, BiomePreset::End, 0)
    };
    assert!(read(&std::fs::read(VANILLA_NETHER_FEATURES).unwrap()).is_err());
    let original: serde_json::Value = serde_json::from_slice(&raw[16..raw.len() - 4]).unwrap();
    assert_eq!(original["minecraft:end"].as_array().unwrap().len(), 5);
    for (path, bad) in [
        (
            "/minecraft:end/0/placement/1/count/distribution/1/data",
            serde_json::json!(10000),
        ),
        (
            "/minecraft:end/1/definition/exact",
            serde_json::json!(false),
        ),
        (
            "/minecraft:end/2/definition/spikes",
            serde_json::json!([{}]),
        ),
        (
            "/minecraft:end/3/placement/2/heightmap",
            serde_json::json!("OCEAN_FLOOR"),
        ),
        (
            "/minecraft:end/4/placement/0/positions/0/0",
            serde_json::json!(1999),
        ),
        (
            "/tags/minecraft:supports_chorus_plant",
            serde_json::json!([]),
        ),
    ] {
        let mut data = original.clone();
        *data.pointer_mut(path).unwrap() = bad;
        let mut bytes = raw[..16].to_vec();
        serde_json::to_writer(&mut bytes, &data).unwrap();
        let mut crc = Crc::new();
        crc.update(&bytes);
        bytes.extend(crc.sum().to_be_bytes());
        assert!(read(&bytes).is_err(), "accepted invalid End field {path}");
    }
}

fn reject_invalid_rooms(registry: &RegistrySnapshot) {
    let raw = std::fs::read(VANILLA_MONSTER_ROOMS).unwrap();
    let original: serde_json::Value = serde_json::from_slice(&raw[16..raw.len() - 4]).unwrap();
    let rows = &original["minecraft:overworld"];
    let ordinary = rows
        .as_array()
        .unwrap()
        .iter()
        .position(|row| row["name"] == "minecraft:monster_room")
        .unwrap();
    assert_eq!(rows[ordinary + 1]["name"], "minecraft:monster_room_deep");
    for (path, bad) in [
        (
            format!("/minecraft:overworld/{ordinary}/placement/0/count"),
            serde_json::json!(9),
        ),
        (
            format!(
                "/minecraft:overworld/{}/placement/2/height/max_inclusive/absolute",
                ordinary + 1
            ),
            serde_json::json!(0),
        ),
        (
            "/tags/minecraft:features_cannot_replace".to_string(),
            serde_json::json!([]),
        ),
    ] {
        let mut data = original.clone();
        *data.pointer_mut(&path).unwrap() = bad;
        let mut bytes = raw[..16].to_vec();
        serde_json::to_writer(&mut bytes, &data).unwrap();
        let mut crc = Crc::new();
        crc.update(&bytes);
        bytes.extend(crc.sum().to_be_bytes());
        assert!(
            TerrainDecorator::from_monster_room_bytes(&bytes, registry, BiomePreset::Overworld, 0)
                .is_err(),
            "accepted invalid room field {path}"
        );
    }
}
