use rustolia::climate::{BiomePreset, VANILLA_CLIMATE};
use rustolia::generation::Generator;
use rustolia::nbt::Tag;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::storage::{Compression, RegionFile, write_new_chunks};
use rustolia::terrain::structure::{
    GeneratedChest, GeneratedTreasure, StructureSpawn, VANILLA_BASTIONS, VANILLA_FORTRESSES,
    VANILLA_FOSSILS, VANILLA_RUINS, VANILLA_STRUCTURES, VANILLA_TEMPLATES, VANILLA_TEMPLES,
};
use rustolia::terrain::{
    GeneratedCrystal, GeneratedGateway, GeneratedNest, VANILLA_AQUATIC, VANILLA_CAVERNS,
    VANILLA_END_FEATURES, VANILLA_FROST, VANILLA_NETHER_FEATURES, VANILLA_NETHER_PATCHES,
    VANILLA_STALKS, VANILLA_TERRAIN, VANILLA_WOODLANDS,
};
use std::{path::Path, process::Command, sync::Arc};

#[path = "generation_parity/nether.rs"]
mod nether;
#[path = "generation_parity/rooms.rs"]
mod rooms;

fn unhex(field: &str) -> Vec<u8> {
    let (bytes, rest) = field.as_bytes().as_chunks::<2>();
    assert!(rest.is_empty());
    bytes
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn compare_blocks(
    registry: &RegistrySnapshot,
    chunk: &rustolia::chunk::ChunkData,
    seed: i64,
    min_y: i32,
    height: usize,
    field: &str,
) {
    use rustolia::chunk_wire::ChunkIds;
    use std::io::Read;
    let pos = chunk.pos();
    let mut data = vec![];
    flate2::read::ZlibDecoder::new(unhex(field).as_slice())
        .read_to_end(&mut data)
        .unwrap();
    assert_eq!(data.len(), 16 * 16 * height * 4);
    for (i, bytes) in data.as_chunks::<4>().0.iter().enumerate() {
        let x = pos.x * 16 + (i / height % 16) as i32;
        let z = pos.z * 16 + (i / height / 16) as i32;
        let y = min_y + (i % height) as i32;
        let state = chunk.block(x, y, z).unwrap();
        assert_eq!(
            registry.block_id(state).unwrap(),
            u32::from_be_bytes(*bytes),
            "seed {seed}, block ({x}, {y}, {z})"
        );
    }
}

fn gradle(script: &str, task: &str, root: &Path) -> String {
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        script,
        task,
    ])
    .args((task == ":canvas-server:rustoliaCityDump").then_some("-PrustoliaCityPopulation"))
    .args(
        (task == ":canvas-server:rustoliaMonsterRoomDump")
            .then_some("-PrustoliaMonsterRoomPopulation"),
    )
    .arg(format!("-PrustoliaRegionRoot={}", root.display()))
    .output()
    .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    text.into_owned()
}

fn prepare(root: &Path, required: impl Fn(&str) -> bool) {
    for (file, script, task) in [
        (
            VANILLA_SNAPSHOT,
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
        ),
        (
            VANILLA_CLIMATE,
            "parity/climate/dump.gradle",
            ":canvas-server:rustoliaClimateDump",
        ),
        (
            VANILLA_TERRAIN,
            "parity/terrain/dump.gradle",
            ":canvas-server:rustoliaTerrainDump",
        ),
        (
            VANILLA_CAVERNS,
            "parity/terrain/caverns.gradle",
            ":canvas-server:rustoliaCavernDump",
        ),
        (
            VANILLA_STRUCTURES,
            "parity/terrain/structures.gradle",
            ":canvas-server:rustoliaStructureDump",
        ),
        (
            VANILLA_TEMPLES,
            "parity/terrain/temples.gradle",
            ":canvas-server:rustoliaTempleDump",
        ),
        (
            VANILLA_TEMPLATES,
            "parity/terrain/templates.gradle",
            ":canvas-server:rustoliaTemplateDump",
        ),
        (
            VANILLA_RUINS,
            "parity/terrain/ruins.gradle",
            ":canvas-server:rustoliaRuinDump",
        ),
        (
            VANILLA_FOSSILS,
            "parity/terrain/fossils.gradle",
            ":canvas-server:rustoliaFossilDump",
        ),
        (
            VANILLA_FORTRESSES,
            "parity/terrain/fortresses.gradle",
            ":canvas-server:rustoliaFortressDump",
        ),
        (
            VANILLA_BASTIONS,
            "parity/terrain/bastions.gradle",
            ":canvas-server:rustoliaBastionDump",
        ),
        (
            VANILLA_AQUATIC,
            "parity/terrain/aquatic.gradle",
            ":canvas-server:rustoliaAquaticDump",
        ),
        (
            VANILLA_STALKS,
            "parity/terrain/stalks.gradle",
            ":canvas-server:rustoliaStalkDump",
        ),
        (
            VANILLA_END_FEATURES,
            "parity/terrain/end_features.gradle",
            ":canvas-server:rustoliaEndFeatureDump",
        ),
        (
            VANILLA_NETHER_FEATURES,
            "parity/terrain/nether_features.gradle",
            ":canvas-server:rustoliaNetherFeatureDump",
        ),
        (
            VANILLA_NETHER_PATCHES,
            "parity/terrain/nether_patches.gradle",
            ":canvas-server:rustoliaNetherPatchDump",
        ),
        (
            VANILLA_FROST,
            "parity/terrain/frost.gradle",
            ":canvas-server:rustoliaFrostDump",
        ),
        (
            VANILLA_WOODLANDS,
            "parity/terrain/woodlands.gradle",
            ":canvas-server:rustoliaWoodlandDump",
        ),
    ] {
        if !required(file) {
            continue;
        }
        let export = match file {
            VANILLA_SNAPSHOT => RegistrySnapshot::needs_export(file).unwrap(),
            _ => !Path::new(file).is_file(),
        };
        if export {
            gradle(script, task, root);
        }
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn java_recomputes_serialized_noise_chunks_in_five_presets() {
    let tmp = tempfile::tempdir().unwrap();
    prepare(tmp.path(), |_| true);
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let pos = ChunkPos::new(-9, 7);
    for (key, preset) in [
        ("overworld", BiomePreset::Overworld),
        ("nether", BiomePreset::Nether),
        ("end", BiomePreset::End),
        ("large_biomes", BiomePreset::LargeBiomes),
        ("amplified", BiomePreset::Amplified),
    ] {
        let generator = Generator::load(registry.clone(), preset, -123456789).unwrap();
        let chunk = generator.generate_density(pos).unwrap();
        let dir = tmp.path().join(key);
        std::fs::create_dir(&dir).unwrap();
        write_new_chunks(
            &dir,
            pos.into(),
            std::slice::from_ref(&chunk),
            Compression::Deflate,
            123,
        )
        .unwrap();
        let stored = RegionFile::open(&dir, pos.into())
            .unwrap()
            .read_chunk(pos)
            .unwrap()
            .unwrap();
        assert_eq!(stored.into_nbt(), chunk.into_nbt());
        assert!(generator.generate(ChunkPos::new(i32::MAX, 0)).is_err());
    }
    let result = gradle(
        "parity/generation/trace.gradle",
        ":canvas-server:rustoliaReadTerrain",
        tmp.path(),
    );
    assert_eq!(
        result.matches("TRACE read terrain minecraft:").count(),
        5,
        "{result}"
    );
    woodland_nest_survives_anvil(registry.clone(), tmp.path());
    lava_lake_preserves_scheduled_air_ticks(registry.clone(), tmp.path());
    buried_treasure_survives_anvil(registry.clone(), tmp.path());
    swamp_hut_requests_survive_anvil(registry.clone(), tmp.path());
    temple_references_survive_anvil(registry.clone(), tmp.path());
    templates_survive_anvil(registry.clone(), tmp.path());
    ocean_ruins_survive_anvil(registry.clone(), tmp.path());
    fossils_survive_anvil(registry.clone(), tmp.path());
    aquatic_survives_anvil(registry.clone(), tmp.path());
    stalks_survive_anvil(registry.clone(), tmp.path());
    nether_patches_survive_anvil(registry.clone(), tmp.path());
    nether_features_survive_anvil(registry.clone(), tmp.path());
    end_features_survive_anvil(registry.clone(), tmp.path());
    end_cities_survive_anvil(registry.clone(), tmp.path());
    fortresses_survive_anvil(registry.clone(), tmp.path());
    bastions_survive_anvil(registry.clone(), tmp.path());
    nether::compare_population(registry, tmp.path());
}

// This seed selects the meadow super birch at block (300, 67). Check
// actual carved terrain here in addition to Java's controlled flat grids.
fn woodland_nest_survives_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let generator = Generator::load(registry, BiomePreset::Overworld, 495)
        .unwrap()
        .with_woodlands()
        .unwrap();
    let pos = ChunkPos::new(18, 4);
    let chunk = generator.generate(pos).unwrap();
    let expected = GeneratedNest {
        pos: [301, 90, 67],
        ticks_in_hive: vec![290, 543],
    };
    assert_eq!(
        chunk.block_entities().unwrap(),
        &[Tag::Compound(expected.to_nbt())]
    );
    let dir = root.join("woodlands");
    std::fs::create_dir(&dir).unwrap();
    write_new_chunks(
        &dir,
        pos.into(),
        std::slice::from_ref(&chunk),
        Compression::Deflate,
        123,
    )
    .unwrap();
    let stored = RegionFile::open(&dir, pos.into())
        .unwrap()
        .read_chunk(pos)
        .unwrap()
        .unwrap();
    assert_eq!(
        *stored.block(301, 90, 67).unwrap().name(),
        "minecraft:bee_nest"
    );
    assert_eq!(*stored.status(), "minecraft:biomes");
    assert_eq!(
        stored.block_entities().unwrap(),
        chunk.block_entities().unwrap()
    );
    let stored_entities = stored.block_entities().unwrap().to_vec();
    let data = stored.into_nbt();
    assert_eq!(
        data.get("rustolia:terrain"),
        Some(&Tag::String("woodlands".into()))
    );
    assert_eq!(data, chunk.into_nbt());
    // Reuse the immutable carved inputs at the next decoration stage.
    let frost = generator.with_frost().unwrap().generate(pos).unwrap();
    assert_eq!(frost.block_entities().unwrap(), stored_entities);
    assert_eq!(
        frost.into_nbt().get("rustolia:terrain"),
        Some(&Tag::String("frost".into()))
    );
}

fn lava_lake_preserves_scheduled_air_ticks(registry: Arc<RegistrySnapshot>, root: &Path) {
    let generator = Generator::load(registry, BiomePreset::Overworld, 9)
        .unwrap()
        .with_caverns()
        .unwrap();
    let pos = ChunkPos::new(0, 0);
    let chunk = generator.generate(pos).unwrap();
    let dir = root.join("caverns");
    std::fs::create_dir(&dir).unwrap();
    write_new_chunks(
        &dir,
        pos.into(),
        std::slice::from_ref(&chunk),
        Compression::Deflate,
        123,
    )
    .unwrap();
    let stored = RegionFile::open(&dir, pos.into())
        .unwrap()
        .read_chunk(pos)
        .unwrap()
        .unwrap();
    assert_eq!(*stored.block(9, 40, 8).unwrap().name(), "minecraft:lava");
    assert_eq!(
        *stored.block(4, 41, 4).unwrap().name(),
        "minecraft:cave_air"
    );
    let data = stored.into_nbt();
    assert_eq!(
        data.get("rustolia:terrain"),
        Some(&Tag::String("caverns".into()))
    );
    let Some(Tag::List(ticks)) = data.get("block_ticks") else {
        panic!("missing lake ticks")
    };
    assert_eq!(ticks.len(), 238);
    assert_eq!(
        ticks[0],
        Tag::Compound(
            [
                ("i", Tag::String("minecraft:cave_air".into())),
                ("x", Tag::Int(4)),
                ("y", Tag::Int(41)),
                ("z", Tag::Int(4)),
                ("t", Tag::Int(0)),
                ("p", Tag::Int(0)),
            ]
            .into_iter()
            .collect()
        )
    );
    assert_eq!(data, chunk.into_nbt());
}

fn buried_treasure_survives_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let generator = Generator::load(registry, BiomePreset::Overworld, 0)
        .unwrap()
        .with_latest()
        .unwrap();
    let source = ChunkPos::new(-108, -60);
    let chunk = generator.generate(source).unwrap();
    let dir = root.join("treasure");
    std::fs::create_dir(&dir).unwrap();
    write_new_chunks(
        &dir,
        source.into(),
        std::slice::from_ref(&chunk),
        Compression::Deflate,
        123,
    )
    .unwrap();
    let stored = RegionFile::open(&dir, source.into())
        .unwrap()
        .read_chunk(source)
        .unwrap()
        .unwrap();
    let pos = [-1719, 61, -951];
    let chest = GeneratedChest {
        pos,
        loot_table: "minecraft:chests/buried_treasure",
        loot_seed: -630752490597695719,
    };
    assert_eq!(
        *stored.block(pos[0], pos[1], pos[2]).unwrap().name(),
        "minecraft:chest"
    );
    assert_eq!(
        stored.block_entities().unwrap(),
        &[Tag::Compound(chest.to_nbt())]
    );
    let piece = GeneratedTreasure {
        source,
        pos,
        chest: Some(chest),
    };
    let nbt = stored.into_nbt();
    assert_eq!(
        nbt.get("structures"),
        Some(&Tag::Compound(piece.structure_nbt()))
    );
    assert_eq!(
        nbt.get("rustolia:terrain"),
        Some(&Tag::String("treasure".into()))
    );
    assert_eq!(nbt, chunk.into_nbt());
    // The older profile must still replay the same seed without the piece.
    let old = generator.with_caverns().unwrap().generate(source).unwrap();
    assert_ne!(
        *old.block(pos[0], pos[1], pos[2]).unwrap().name(),
        "minecraft:chest"
    );
    assert!(old.block_entities().unwrap().is_empty());
}

fn swamp_hut_requests_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let generator = Generator::load(registry, BiomePreset::Overworld, 0)
        .unwrap()
        .with_swamp_huts()
        .unwrap();
    let source = ChunkPos::new(-3981, -4058);
    let chunk = generator.generate(source).unwrap();
    let dir = root.join("swamp_huts");
    std::fs::create_dir(&dir).unwrap();
    write_new_chunks(
        &dir,
        source.into(),
        std::slice::from_ref(&chunk),
        Compression::Deflate,
        123,
    )
    .unwrap();
    let stored = RegionFile::open(&dir, source.into())
        .unwrap()
        .read_chunk(source)
        .unwrap()
        .unwrap();
    assert_eq!(
        *stored.block(-63691, 64, -64926).unwrap().name(),
        "minecraft:spruce_planks"
    );
    let nbt = stored.into_nbt();
    let requests = ["minecraft:witch", "minecraft:cat"].map(|id| {
        let spawn = StructureSpawn {
            id,
            block: [-63691, 65, -64926],
        };
        assert_eq!(spawn.position(), [-63690.5, 65., -64925.5]);
        Tag::Compound(spawn.request_nbt())
    });
    assert_eq!(
        nbt.get("rustolia:pending_structure_spawns"),
        Some(&Tag::List(requests.into()))
    );
    assert_eq!(
        nbt.get("rustolia:terrain"),
        Some(&Tag::String("swamp_huts".into()))
    );
    let Some(Tag::Compound(data)) = nbt.get("structures") else {
        panic!("missing structures")
    };
    let Some(Tag::Compound(refs)) = data.get("References") else {
        panic!("missing references")
    };
    assert_eq!(
        refs.get("minecraft:swamp_hut"),
        Some(&Tag::LongArray(vec![source.packed()]))
    );
    assert_eq!(nbt, chunk.into_nbt());
    let old = generator
        .with_treasure()
        .unwrap()
        .generate(source)
        .unwrap()
        .into_nbt();
    assert!(old.get("rustolia:pending_structure_spawns").is_none());
}

fn temple_references_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let generator = Generator::load(registry, BiomePreset::Overworld, 0)
        .unwrap()
        .with_temples()
        .unwrap();
    let dir = root.join("temples");
    std::fs::create_dir(&dir).unwrap();
    for (source, name, counts) in [
        (
            ChunkPos::new(-731, -4078),
            "minecraft:jungle_pyramid",
            &[4usize][..],
        ),
        (
            ChunkPos::new(562, -4091),
            "minecraft:desert_pyramid",
            &[6, 4, 0, 0][..],
        ),
    ] {
        // Request the southeast reference first to exercise independent
        // generation without a previously loaded structure start.
        let mut chunks = (0..counts.len() as i32)
            .rev()
            .map(|i| {
                generator
                    .generate(ChunkPos::new(source.x + (i & 1), source.z + (i >> 1)))
                    .unwrap()
            })
            .collect::<Vec<_>>();
        chunks.reverse();
        write_new_chunks(&dir, source.into(), &chunks, Compression::Deflate, 123).unwrap();
        let mut region = RegionFile::open(&dir, source.into()).unwrap();
        for (chunk, &count) in chunks.into_iter().zip(counts) {
            let pos = chunk.pos();
            let stored = region.read_chunk(pos).unwrap().unwrap();
            let entities = stored.block_entities().unwrap();
            assert_eq!(entities.len(), count);
            if pos == ChunkPos::new(563, -4091) {
                assert_eq!(
                    *stored.block(9008, 71, -65450).unwrap().name(),
                    "minecraft:suspicious_sand"
                );
                let Tag::Compound(first) = &entities[0] else {
                    panic!("missing archaeology tag")
                };
                assert_eq!(
                    first.get("LootTableSeed"),
                    Some(&Tag::Long(2476374795575367))
                );
            }
            let nbt = stored.into_nbt();
            assert_eq!(
                nbt.get("rustolia:terrain"),
                Some(&Tag::String("temples".into()))
            );
            let Some(Tag::Compound(data)) = nbt.get("structures") else {
                panic!("missing structure data")
            };
            let Some(Tag::Compound(starts)) = data.get("starts") else {
                panic!("missing starts")
            };
            let Some(Tag::Compound(refs)) = data.get("References") else {
                panic!("missing references")
            };
            assert_eq!(refs.get(name), Some(&Tag::LongArray(vec![source.packed()])));
            assert_eq!(starts.get(name).is_some(), pos == source);
            assert_eq!(nbt, chunk.into_nbt());
        }
    }
}

fn templates_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let generator = Generator::load(registry, BiomePreset::Overworld, 0)
        .unwrap()
        .with_templates()
        .unwrap();
    let dir = root.join("templates");
    std::fs::create_dir(&dir).unwrap();
    for (key, source, neighbor) in [
        (
            "minecraft:igloo",
            ChunkPos::new(-2739, -4085),
            ChunkPos::new(-2740, -4085),
        ),
        (
            "minecraft:shipwreck",
            ChunkPos::new(-4073, -4102),
            ChunkPos::new(-4073, -4101),
        ),
    ] {
        // Both templates extend into a previously requested destination.
        let chunks = [neighbor, source].map(|pos| generator.generate(pos).unwrap());
        write_new_chunks(&dir, source.into(), &chunks, Compression::Deflate, 123).unwrap();
        let mut region = RegionFile::open(&dir, source.into()).unwrap();
        for chunk in chunks {
            let pos = chunk.pos();
            let stored = region.read_chunk(pos).unwrap().unwrap();
            let data = stored.into_nbt();
            assert_eq!(
                data.get("rustolia:terrain"),
                Some(&Tag::String("templates".into()))
            );
            let Some(Tag::Compound(structures)) = data.get("structures") else {
                panic!("missing structures")
            };
            let Some(Tag::Compound(starts)) = structures.get("starts") else {
                panic!("missing starts")
            };
            let Some(Tag::Compound(refs)) = structures.get("References") else {
                panic!("missing references")
            };
            assert_eq!(refs.get(key), Some(&Tag::LongArray(vec![source.packed()])));
            assert_eq!(starts.get(key).is_some(), pos == source);
            let Some(Tag::List(entities)) = data.get("block_entities") else {
                panic!("missing block entities")
            };
            let find = |name: &str| {
                entities
                    .iter()
                    .find_map(|entry| match entry {
                        Tag::Compound(t) if t.get("id") == Some(&Tag::String(name.into())) => {
                            Some(t)
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            match (key, pos == source) {
                ("minecraft:igloo", false) => {
                    let Some(Tag::List(requests)) = data.get("rustolia:pending_structure_spawns")
                    else {
                        panic!("missing igloo inhabitants")
                    };
                    assert_eq!(requests.len(), 2);
                    for (request, name) in requests
                        .iter()
                        .zip(["minecraft:villager", "minecraft:zombie_villager"])
                    {
                        let Tag::Compound(t) = request else {
                            panic!("invalid request")
                        };
                        assert_eq!(t.get("id"), Some(&Tag::String(name.into())));
                        let Some(Tag::Compound(payload)) = t.get("entity") else {
                            panic!("missing villager NBT")
                        };
                        assert!(payload.get("UUID").is_none());
                        assert!(matches!(payload.get("Pos"),Some(Tag::List(loc)) if loc.len()==3));
                    }
                    assert!(find("minecraft:sign").get("front_text").is_some());
                }
                ("minecraft:igloo", true) => {
                    assert_eq!(
                        find("minecraft:chest").get("LootTableSeed"),
                        Some(&Tag::Long(5101752944649672727))
                    );
                    assert!(
                        matches!(find("minecraft:brewing_stand").get("Items"),Some(Tag::List(items)) if items.len()==1)
                    );
                }
                ("minecraft:shipwreck", false) => {
                    let chest = find("minecraft:chest");
                    assert_eq!(
                        chest.get("LootTableSeed"),
                        Some(&Tag::Long(-5152386875870763495))
                    );
                    assert_eq!(
                        chest.get("LootTable"),
                        Some(&Tag::String("minecraft:chests/shipwreck_supply".into()))
                    );
                    let Some(Tag::List(ticks)) = data.get("fluid_ticks") else {
                        panic!("missing scheduled water")
                    };
                    assert!(ticks.iter().any(|tick|matches!(tick,Tag::Compound(t) if t.get("t")==Some(&Tag::Int(5)) && t.get("i")==Some(&Tag::String("minecraft:water".into())))));
                }
                ("minecraft:shipwreck", true) => {
                    let Some(Tag::Compound(ship)) = starts.get(key) else {
                        panic!("missing shipwreck")
                    };
                    let Some(Tag::List(pieces)) = ship.get("Children") else {
                        panic!("missing hull")
                    };
                    assert!(
                        matches!(pieces.as_slice(),[Tag::Compound(p)] if p.get("height_adjusted")==Some(&Tag::Byte(1)) && p.get("TPY")==Some(&Tag::Int(59)))
                    );
                }
                _ => unreachable!(),
            }
            assert_eq!(data, chunk.into_nbt());
        }
    }
}

fn ocean_ruins_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let generator = Generator::load(registry, BiomePreset::Overworld, 0)
        .unwrap()
        .with_ruins()
        .unwrap();
    let dir = root.join("ruins");
    std::fs::create_dir(&dir).unwrap();

    // The cold cluster's outlying building is two chunks west of its
    // origin. Generate it first to exercise the expanded terrain halo.
    let source = ChunkPos::new(-3834, -4094);
    let satellite = ChunkPos::new(-3836, -4093);
    let warm = ChunkPos::new(443, -4098);
    for (origin, positions) in [(source, &[satellite, source][..]), (warm, &[warm][..])] {
        let chunks = positions
            .iter()
            .map(|&p| generator.generate(p).unwrap())
            .collect::<Vec<_>>();
        write_new_chunks(&dir, origin.into(), &chunks, Compression::Deflate, 123).unwrap();
        let mut region = RegionFile::open(&dir, origin.into()).unwrap();
        for chunk in chunks {
            let pos = chunk.pos();
            let stored = region.read_chunk(pos).unwrap().unwrap();
            let (key, brushable, table) = if origin == warm {
                (
                    "minecraft:ocean_ruin_warm",
                    "minecraft:suspicious_sand",
                    "minecraft:archaeology/ocean_ruin_warm",
                )
            } else {
                (
                    "minecraft:ocean_ruin_cold",
                    "minecraft:suspicious_gravel",
                    "minecraft:archaeology/ocean_ruin_cold",
                )
            };
            let (block, seed) = if pos == satellite {
                ([-61362, 37, -65483], 4471118045569910466)
            } else if pos == source {
                ([-61340, 37, -65500], 1504439080630239183)
            } else {
                ([7091, 31, -65568], -4350748960639145986)
            };
            assert_eq!(
                *stored.block(block[0], block[1], block[2]).unwrap().name(),
                brushable
            );
            let entities = stored.block_entities().unwrap();
            assert!(entities.iter().any(|e|matches!(e,Tag::Compound(t) if t.get("id")==Some(&Tag::String("minecraft:brushable_block".into())) && t.get("LootTable")==Some(&Tag::String(table.into())) && t.get("LootTableSeed")==Some(&Tag::Long(seed)))));
            if pos == source {
                assert!(entities.iter().any(|e|matches!(e,Tag::Compound(t) if t.get("LootTableSeed")==Some(&Tag::Long(7455869984675822634)) && t.get("LootTable")==Some(&Tag::String("minecraft:chests/underwater_ruin_big".into())))));
            }
            let data = stored.into_nbt();
            assert_eq!(
                data.get("rustolia:terrain"),
                Some(&Tag::String("ruins".into()))
            );
            let Some(Tag::Compound(structures)) = data.get("structures") else {
                panic!("missing structure data")
            };
            let Some(Tag::Compound(starts)) = structures.get("starts") else {
                panic!("missing starts")
            };
            let Some(Tag::Compound(refs)) = structures.get("References") else {
                panic!("missing references")
            };
            assert_eq!(refs.get(key), Some(&Tag::LongArray(vec![origin.packed()])));
            assert_eq!(starts.get(key).is_some(), pos == origin);
            if pos == source {
                let Some(Tag::Compound(start)) = starts.get(key) else {
                    panic!("missing cold ruin")
                };
                assert!(
                    matches!(start.get("Children"),Some(Tag::List(pieces)) if pieces.len()==21)
                );
            }
            if pos == satellite {
                let Some(Tag::List(requests)) = data.get("rustolia:pending_structure_spawns")
                else {
                    panic!("missing drowned requests")
                };
                assert_eq!(requests.len(), 2);
                assert!(requests.iter().all(|e|matches!(e,Tag::Compound(t) if t.get("id")==Some(&Tag::String("minecraft:drowned".into())))));
            }
            let Some(Tag::List(ticks)) = data.get("block_ticks") else {
                panic!("missing scheduled falling blocks")
            };
            assert!(ticks.iter().any(|e|matches!(e,Tag::Compound(t) if t.get("t")==Some(&Tag::Int(2)) && t.get("i")==Some(&Tag::String(brushable.into())))));
            assert_eq!(data, chunk.into_nbt());
        }
    }
}

fn fossils_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let dir = root.join("fossils");
    std::fs::create_dir(&dir).unwrap();
    let ghast = ChunkPos::new(-42, -256);
    let shared = ChunkPos::new(-43, -256);
    let source = ChunkPos::new(-136, -256);
    let neighbor = ChunkPos::new(-136, -255);
    let halo = ChunkPos::new(-135, -256);
    let generator = Generator::load(registry, BiomePreset::Nether, 0)
        .unwrap()
        .with_caverns()
        .unwrap();
    // Populate the old cache before enabling density adjustments.
    let old = generator.generate(ghast).unwrap();
    assert_eq!(
        *old.block(-672, 76, -4096).unwrap().name(),
        "minecraft:soul_sand"
    );
    let generator = generator.with_fossils().unwrap();
    for (origin, positions) in [
        (ghast, &[shared, ghast][..]),
        (source, &[halo, neighbor, source][..]),
    ] {
        let chunks = positions
            .iter()
            .map(|&p| generator.generate(p).unwrap())
            .collect::<Vec<_>>();
        write_new_chunks(&dir, origin.into(), &chunks, Compression::Deflate, 123).unwrap();
        let mut region = RegionFile::open(&dir, origin.into()).unwrap();
        for chunk in chunks {
            let pos = chunk.pos();
            let stored = region.read_chunk(pos).unwrap().unwrap();
            let (point, expected) = if pos == ghast {
                assert_eq!(
                    *stored.block(-672, 76, -4096).unwrap().name(),
                    "minecraft:air"
                );
                ([-670, 76, -4090], "minecraft:dried_ghast")
            } else if pos == shared {
                ([-688, 0, -4096], "minecraft:bedrock")
            } else if pos == halo {
                // Outside the bone bounding box, inside the beard.
                ([-2160, 30, -4091], "minecraft:soul_sand")
            } else if pos == neighbor {
                ([-2165, 35, -4080], "minecraft:bone_block")
            } else {
                ([-2164, 35, -4082], "minecraft:bone_block")
            };
            assert_eq!(
                *stored.block(point[0], point[1], point[2]).unwrap().name(),
                expected
            );
            let data = stored.into_nbt();
            assert_eq!(
                data.get("rustolia:terrain"),
                Some(&Tag::String("fossils".into()))
            );
            let Some(Tag::Compound(structures)) = data.get("structures") else {
                panic!("missing structure data")
            };
            let Some(Tag::Compound(starts)) = structures.get("starts") else {
                panic!("missing starts")
            };
            let Some(Tag::Compound(refs)) = structures.get("References") else {
                panic!("missing references")
            };
            let key = "minecraft:nether_fossil";
            let mut ids = vec![origin.packed()];
            if pos == shared {
                // The Java reference set returns the eastern source first.
                ids.push(ChunkPos::new(-44, -256).packed());
            }
            assert_eq!(refs.get(key), Some(&Tag::LongArray(ids)));
            assert_eq!(starts.get(key).is_some(), pos == origin);
            if pos == origin {
                let Some(Tag::Compound(start)) = starts.get(key) else {
                    panic!("missing fossil start")
                };
                let Some(Tag::List(children)) = start.get("Children") else {
                    panic!("missing fossil pieces")
                };
                let template = if pos == ghast {
                    "minecraft:nether_fossils/fossil_1"
                } else {
                    "minecraft:nether_fossils/fossil_7"
                };
                assert!(
                    matches!(children.as_slice(), [Tag::Compound(piece)] if piece.get("Template")==Some(&Tag::String(template.into())))
                );
            }
            assert_eq!(data, chunk.into_nbt());
        }
    }
    let restored = generator.with_caverns().unwrap().generate(ghast).unwrap();
    assert_eq!(restored.into_nbt(), old.into_nbt());
}

fn aquatic_survives_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let dir = root.join("aquatic");
    std::fs::create_dir(&dir).unwrap();
    let warm = ChunkPos::new(30, -150);
    let deep = ChunkPos::new(-1960, -192);
    let river = ChunkPos::new(-2260, -192);
    let generator = Generator::load(registry.clone(), BiomePreset::Overworld, 0)
        .unwrap()
        .with_aquatic()
        .unwrap();
    for pos in [warm, deep, river] {
        let chunk = generator.generate(pos).unwrap();
        let stored = round_trip(&dir, &chunk);
        if pos == warm {
            assert_eq!(
                *stored.block(482, 32, -2391).unwrap().name(),
                "minecraft:brain_coral_block"
            );
            assert_eq!(
                *stored.block(482, 34, -2396).unwrap().name(),
                "minecraft:tube_coral_fan"
            );
            let fan = stored.block(480, 27, -2394).unwrap();
            assert_eq!(*fan.name(), "minecraft:brain_coral_wall_fan");
            assert_eq!(*fan.property("waterlogged").unwrap(), "true");
            let pickles = stored.block(480, 28, -2396).unwrap();
            assert_eq!(*pickles.name(), "minecraft:sea_pickle");
            assert!(
                (1..=4).contains(
                    &pickles
                        .property("pickles")
                        .unwrap()
                        .to_string_lossy()
                        .parse::<i32>()
                        .unwrap()
                )
            );
        } else if pos == deep {
            for y in 36..39 {
                assert_eq!(
                    *stored.block(-31360, y, -3072).unwrap().name(),
                    "minecraft:kelp_plant"
                );
            }
            let tip = stored.block(-31360, 39, -3072).unwrap();
            assert_eq!(*tip.name(), "minecraft:kelp");
            assert!(
                (20..=23).contains(
                    &tip.property("age")
                        .unwrap()
                        .to_string_lossy()
                        .parse::<i32>()
                        .unwrap()
                )
            );
        } else {
            assert_eq!(
                *stored.block(-36160, 36, -3068).unwrap().name(),
                "minecraft:seagrass"
            );
            for (y, half) in [(36, "lower"), (37, "upper")] {
                let grass = stored.block(-36160, y, -3072).unwrap();
                assert_eq!(*grass.name(), "minecraft:tall_seagrass");
                // Anvil palettes can represent the default lower state
                // as a bare name. Resolve both encodings to runtime IDs.
                let name = "minecraft:tall_seagrass";
                let actual = if let Some(value) = grass.property("half") {
                    registry.block_state_id(name, &[("half", &value.to_string_lossy())])
                } else {
                    registry.default_block_state(name)
                };
                assert_eq!(
                    actual.unwrap(),
                    registry.block_state_id(name, &[("half", half)]).unwrap()
                );
            }
        }
        let data = stored.into_nbt();
        assert_eq!(
            data.get("rustolia:terrain"),
            Some(&Tag::String("aquatic".into()))
        );
        assert_eq!(data, chunk.into_nbt());
    }
    let previous = generator.with_fossils().unwrap().generate(warm).unwrap();
    assert_eq!(
        *previous.block(480, 28, -2396).unwrap().name(),
        "minecraft:water"
    );
}

fn round_trip(dir: &Path, chunk: &rustolia::chunk::ChunkData) -> rustolia::chunk::ChunkData {
    let pos = chunk.pos();
    write_new_chunks(
        dir,
        pos.into(),
        std::slice::from_ref(chunk),
        Compression::Deflate,
        123,
    )
    .unwrap();
    RegionFile::open(dir, pos.into())
        .unwrap()
        .read_chunk(pos)
        .unwrap()
        .unwrap()
}

fn stalks_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let dir = root.join("stalks");
    std::fs::create_dir(&dir).unwrap();
    let generator = Generator::load(registry, BiomePreset::Overworld, 0)
        .unwrap()
        .with_stalks()
        .unwrap();
    let bamboo = ChunkPos::new(-2649, -1024);
    let desert = ChunkPos::new(-1626, -1012);
    let swamp = ChunkPos::new(1443, -1022);
    for pos in [bamboo, desert, swamp] {
        let chunk = generator.generate(pos).unwrap();
        let stored = round_trip(&dir, &chunk);
        if pos == bamboo {
            assert_eq!(
                *stored.block(-42384, 72, -16384).unwrap().name(),
                "minecraft:podzol"
            );
            for (y, leaves, stage) in [
                (73, "none", "0"),
                (86, "small", "0"),
                (87, "large", "0"),
                (88, "large", "1"),
            ] {
                let stalk = stored.block(-42384, y, -16383).unwrap();
                assert_eq!(*stalk.name(), "minecraft:bamboo");
                assert_eq!(*stalk.property("age").unwrap(), "1");
                assert_eq!(*stalk.property("leaves").unwrap(), leaves);
                assert_eq!(*stalk.property("stage").unwrap(), stage);
            }
        } else if pos == desert {
            assert_eq!(
                *stored.block(-26011, 74, -16186).unwrap().name(),
                "minecraft:cactus"
            );
            assert_eq!(
                *stored.block(-26011, 75, -16186).unwrap().name(),
                "minecraft:cactus_flower"
            );
        } else {
            for y in 63..=64 {
                assert_eq!(
                    *stored.block(23103, y, -16340).unwrap().name(),
                    "minecraft:sugar_cane"
                );
            }
        }
        let data = stored.into_nbt();
        assert_eq!(
            data.get("rustolia:terrain"),
            Some(&Tag::String("stalks".into()))
        );
        assert_eq!(data, chunk.into_nbt());
    }
}

fn nether_patches_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let dir = root.join("nether_patches");
    std::fs::create_dir(&dir).unwrap();
    let generator = Generator::load(registry, BiomePreset::Nether, 0)
        .unwrap()
        .with_stalks()
        .unwrap();
    let forest = ChunkPos::new(-7, 18);
    let old = generator.generate(forest).unwrap().into_nbt();
    let generator = generator.with_nether_patches().unwrap();
    for (pos, points) in [
        (
            forest,
            &[
                ([-104, 113, 290], "glowstone"),
                ([-108, 54, 299], "crimson_fungus"),
                ([-112, 58, 303], "crimson_roots"),
                ([-106, 52, 294], "warped_fungus"),
            ][..],
        ),
        (
            ChunkPos::new(34, 1),
            &[
                ([544, 4, 16], "basalt"),
                ([544, 120, 16], "blackstone"),
                ([547, 87, 16], "glowstone"),
            ][..],
        ),
        (
            ChunkPos::new(567, -220),
            &[
                ([9072, 47, -3516], "nether_sprouts"),
                ([9072, 46, -3510], "warped_roots"),
            ][..],
        ),
        (
            ChunkPos::new(157, -50),
            &[
                ([2512, 84, -788], "fire"),
                ([2516, 81, -795], "red_mushroom"),
            ][..],
        ),
        (
            ChunkPos::new(444, -169),
            &[([7104, 108, -2703], "soul_fire")][..],
        ),
    ] {
        let chunk = generator.generate(pos).unwrap();
        let stored = round_trip(&dir, &chunk);
        for &([x, y, z], block) in points {
            assert_eq!(
                stored.block(x, y, z).unwrap().name().to_string_lossy(),
                format!("minecraft:{block}")
            );
        }
        let nbt = stored.into_nbt();
        assert_eq!(
            nbt.get("rustolia:terrain"),
            Some(&Tag::String("nether_patches".into()))
        );
        assert_eq!(nbt, chunk.into_nbt());
    }
    let previous = generator.with_stalks().unwrap();
    assert_eq!(old, previous.generate(forest).unwrap().into_nbt());
}

fn nether_features_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let dir = root.join("nether_features");
    std::fs::create_dir(&dir).unwrap();
    let generator = Generator::load(registry, BiomePreset::Nether, 0)
        .unwrap()
        .with_nether_patches()
        .unwrap();
    let forest = ChunkPos::new(-7, 18);
    let old = generator.generate(forest).unwrap().into_nbt();
    let generator = generator.with_nether_features().unwrap();
    for (pos, points) in [
        (
            forest,
            &[
                ([-112, 56, 299], "crimson_stem"),
                ([-112, 55, 288], "nether_wart_block"),
                ([-112, 65, 302], "shroomlight"),
                ([-111, 54, 289], "weeping_vines"),
                ([-111, 55, 289], "weeping_vines_plant"),
            ][..],
        ),
        (
            ChunkPos::new(34, 1),
            &[
                ([544, 23, 16], "basalt"),
                ([544, 60, 16], "lava"),
                ([544, 103, 20], "magma_block"),
            ][..],
        ),
        (
            ChunkPos::new(813, -322),
            &[
                ([13008, 92, -5139], "warped_stem"),
                ([13008, 62, -5152], "warped_wart_block"),
                ([13012, 63, -5143], "twisting_vines"),
                ([13012, 57, -5143], "twisting_vines_plant"),
            ][..],
        ),
    ] {
        let chunk = generator.generate(pos).unwrap();
        let stored = round_trip(&dir, &chunk);
        for &([x, y, z], block) in points {
            assert_eq!(
                stored.block(x, y, z).unwrap().name().to_string_lossy(),
                format!("minecraft:{block}")
            );
        }
        let nbt = stored.into_nbt();
        assert_eq!(
            nbt.get("rustolia:terrain"),
            Some(&Tag::String("nether_features".into()))
        );
        assert_eq!(nbt, chunk.into_nbt());
    }
    let previous = generator.with_nether_patches().unwrap();
    assert_eq!(old, previous.generate(forest).unwrap().into_nbt());
}

fn end_features_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let load = |seed| Generator::load(registry.clone(), BiomePreset::End, seed).unwrap();
    let generator = load(0).with_nether_features().unwrap();
    let highlands = ChunkPos::new(-188, 62);
    let old = generator.generate(highlands).unwrap().into_nbt();
    let generator = generator.with_end_features().unwrap();
    let store = |seed: i64, chunk: rustolia::chunk::ChunkData| {
        let p = chunk.pos();
        let dir = root.join(format!("end_{seed}_{}_{}", p.x, p.z));
        std::fs::create_dir(&dir).unwrap();
        let stored = round_trip(&dir, &chunk);
        let nbt = stored.to_nbt();
        assert_eq!(
            nbt.get("rustolia:terrain"),
            Some(&Tag::String("end_features".into()))
        );
        assert_eq!(nbt, chunk.into_nbt());
        stored
    };
    let gateway = GeneratedGateway {
        pos: [-3000, 64, 1004],
    };
    let land = store(0, generator.generate(highlands).unwrap());
    assert_eq!(
        land.block_entities().unwrap(),
        &[Tag::Compound(gateway.to_nbt())]
    );
    for ([x, y, z], name) in [
        (gateway.pos, "end_gateway"),
        ([-3001, 63, 1004], "bedrock"),
        ([-3008, 61, 1004], "chorus_plant"),
        ([-3008, 62, 1004], "chorus_flower"),
    ] {
        assert_eq!(
            land.block(x, y, z).unwrap().name().to_string_lossy(),
            format!("minecraft:{name}")
        );
    }
    let island = store(0, generator.generate(ChunkPos::new(26, 60)).unwrap());
    assert_eq!(
        *island.block(416, 57, 960).unwrap().name(),
        "minecraft:end_stone"
    );
    for cz in [-1, 0] {
        let platform = store(0, generator.generate(ChunkPos::new(6, cz)).unwrap());
        for x in 98..=102 {
            for z in -2..=2 {
                if z >> 4 != cz {
                    continue;
                }
                assert_eq!(
                    *platform.block(x, 48, z).unwrap().name(),
                    "minecraft:obsidian"
                );
                for y in 49..=51 {
                    assert_eq!(*platform.block(x, y, z).unwrap().name(), "minecraft:air");
                }
            }
        }
    }
    let other = load(i64::MAX).with_end_features().unwrap();
    for (seed, sampler, pos, yaw_bits) in [
        (0, &generator, [42, 95, 0], 1124788551),
        (0, &generator, [-13, 83, -40], 1115439118),
        (i64::MAX, &other, [42, 104, 0], 1117266515),
    ] {
        let [x, y, z] = pos;
        let spike = store(
            seed,
            sampler.generate(ChunkPos::new(x >> 4, z >> 4)).unwrap(),
        );
        assert_eq!(
            *spike.block(x, y - 2, z).unwrap().name(),
            "minecraft:obsidian"
        );
        assert_eq!(
            *spike.block(x, y - 1, z).unwrap().name(),
            "minecraft:bedrock"
        );
        assert_eq!(*spike.block(x, y, z).unwrap().name(), "minecraft:fire");
        if x == -13 {
            assert_eq!(
                *spike.block(x - 2, y - 1, z - 2).unwrap().name(),
                "minecraft:iron_bars"
            );
        }
        let crystal = GeneratedCrystal { pos, yaw_bits };
        assert_eq!(
            spike.into_nbt().get("rustolia:pending_structure_spawns"),
            Some(&Tag::List(vec![Tag::Compound(crystal.request_nbt())]))
        );
    }
    let previous = generator.with_nether_features().unwrap();
    assert_eq!(old, previous.generate(highlands).unwrap().into_nbt());
}

fn end_cities_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let trace = gradle(
        "parity/terrain/cities.gradle",
        ":canvas-server:rustoliaCityDump",
        root,
    );
    let mut expected = trace.lines().filter(|line| line.starts_with("POPULATED "));
    let dir = root.join("end_cities");
    std::fs::create_dir(&dir).unwrap();
    let generator = Generator::load(registry.clone(), BiomePreset::End, 0)
        .unwrap()
        .with_end_features()
        .unwrap();
    let source = ChunkPos::new(287, -257);
    let old = generator.generate(source).unwrap().into_nbt();
    let generator = generator.with_end_cities().unwrap();
    let mut check = |generator: &Generator, origin: ChunkPos, [x, y, z]: [i32; 3], name: &str| {
        let pos = ChunkPos::new(x >> 4, z >> 4);
        let chunk = generator.generate(pos).unwrap();
        let stored = round_trip(&dir, &chunk);
        // Compare the entire saved column volume after both city templates
        // and ordinary End features have populated the nine source chunks.
        use rustolia::chunk_wire::ChunkIds;
        let mut crc = flate2::Crc::new();
        for dz in 0..16 {
            for dx in 0..16 {
                let mut column = [0; 1024];
                for (y, bytes) in column.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let state = stored
                        .block(pos.x * 16 + dx, y as i32, pos.z * 16 + dz)
                        .unwrap();
                    bytes.copy_from_slice(&registry.block_id(state).unwrap().to_le_bytes());
                }
                crc.update(&column);
            }
        }
        assert_eq!(
            expected.next().unwrap(),
            format!(
                "POPULATED {} {} {} {}",
                generator.seed(),
                pos.x,
                pos.z,
                crc.sum()
            )
        );
        assert_eq!(
            stored.block(x, y, z).unwrap().name().to_string_lossy(),
            format!("minecraft:{name}")
        );
        let nbt = stored.to_nbt();
        assert_eq!(
            nbt.get("rustolia:terrain"),
            Some(&Tag::String("end_cities".into()))
        );
        let Some(Tag::Compound(structures)) = nbt.get("structures") else {
            panic!("missing city structures")
        };
        let Some(Tag::Compound(refs)) = structures.get("References") else {
            panic!("missing city reference")
        };
        assert_eq!(
            refs.get("minecraft:end_city"),
            Some(&Tag::LongArray(vec![origin.packed()]))
        );
        let Some(Tag::Compound(starts)) = structures.get("starts") else {
            panic!("missing starts")
        };
        if origin == pos {
            let Some(Tag::Compound(start)) = starts.get("minecraft:end_city") else {
                panic!("missing city start")
            };
            let Some(Tag::List(children)) = start.get("Children") else {
                panic!("missing city pieces")
            };
            assert_eq!(children.len(), 9);
            assert_eq!(start.get("ChunkX"), Some(&Tag::Int(pos.x)));
            assert_eq!(start.get("ChunkZ"), Some(&Tag::Int(pos.z)));
        } else {
            assert!(starts.get("minecraft:end_city").is_none());
        }
        assert_eq!(nbt, chunk.into_nbt());
        stored
    };
    // Each quarter of this city belongs to a different region file. Ask for
    // the non-origin chunks first so their placement cannot depend on a save.
    for (point, block) in [
        ([4608, 71, -4095], "end_stone_bricks"),
        ([4609, 68, -4103], "purpur_block"),
        ([4603, 71, -4095], "end_stone_bricks"),
        ([4598, 68, -4103], "purpur_block"),
    ] {
        let chunk = check(&generator, source, point, block);
        if chunk.pos() == source {
            let nbt = chunk.into_nbt();
            let Some(Tag::List(requests)) = nbt.get("rustolia:pending_structure_spawns") else {
                panic!("missing sentry")
            };
            let [Tag::Compound(sentry)] = requests.as_slice() else {
                panic!("unexpected sentries")
            };
            assert_eq!(
                sentry.get("id"),
                Some(&Tag::String("minecraft:shulker".into()))
            );
            assert_eq!(
                sentry.get("block"),
                Some(&Tag::IntArray(vec![4602, 91, -4101]))
            );
        }
    }
    // The tower reaches above the End's 128 noise layers. Its ship occupies
    // another region, with both treasure chests, a dragon head and a frame.
    let origin = ChunkPos::new(-96, -254);
    check(&generator, origin, [-1561, 141, -4089], "purpur_block");
    let ship = check(&generator, origin, [-1461, 108, -4091], "dragon_wall_head");
    for (z, loot_seed) in [(-4092, 8394240571869457815), (-4090, -6617839425922302022)] {
        let chest = GeneratedChest {
            pos: [-1468, 104, z],
            loot_table: "minecraft:chests/end_city_treasure",
            loot_seed,
        };
        assert!(
            ship.block_entities()
                .unwrap()
                .contains(&Tag::Compound(chest.to_nbt()))
        );
    }
    let nbt = ship.into_nbt();
    let Some(Tag::List(requests)) = nbt.get("rustolia:pending_structure_spawns") else {
        panic!("missing ship requests")
    };
    let [_, Tag::Compound(frame)] = requests.as_slice() else {
        panic!("missing frame")
    };
    for (key, value) in [
        ("id", "minecraft:item_frame"),
        ("item", "minecraft:elytra"),
        ("facing", "west"),
    ] {
        assert_eq!(frame.get(key), Some(&Tag::String(value.into())));
    }
    assert_eq!(
        frame.get("block"),
        Some(&Tag::IntArray(vec![-1468, 105, -4091]))
    );
    let negative = Generator::load(registry.clone(), BiomePreset::End, -123456789)
        .unwrap()
        .with_end_cities()
        .unwrap();
    check(
        &negative,
        ChunkPos::new(-239, -256),
        [-3764, 152, -4097],
        "purpur_block",
    );
    let other = Generator::load(registry.clone(), BiomePreset::End, i64::MAX)
        .unwrap()
        .with_end_cities()
        .unwrap();
    let distant = check(
        &other,
        ChunkPos::new(63, -195),
        [1044, 86, -3107],
        "end_stone_bricks",
    );
    assert!(
        distant
            .into_nbt()
            .get("rustolia:pending_structure_spawns")
            .is_some()
    );
    assert!(expected.next().is_none());
    let previous = generator.with_end_features().unwrap();
    assert_eq!(old, previous.generate(source).unwrap().into_nbt());
}

// A rejected bastion leads to a fortress whose reference box spans four
// regions. Generate the origin last, including a reference-only corner.
fn fortresses_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let dir = root.join("fortresses");
    std::fs::create_dir(&dir).unwrap();
    let generator = Generator::load(registry, BiomePreset::Nether, 0)
        .unwrap()
        .with_end_cities()
        .unwrap();
    let source = ChunkPos::new(-126, -251);
    let old = generator.generate(source).unwrap().into_nbt();
    let generator = generator.with_fortresses().unwrap();
    for region in [
        &[(-129, -257)][..],
        &[(-127, -257)],
        &[(-131, -251)],
        &[(-128, -252), (-125, -253), (-128, -251), (-126, -251)],
    ] {
        let chunks = region
            .iter()
            .map(|&(x, z)| generator.generate(ChunkPos::new(x, z)).unwrap())
            .collect::<Vec<_>>();
        let key = chunks[0].pos().into();
        write_new_chunks(&dir, key, &chunks, Compression::Deflate, 123).unwrap();
        let mut file = RegionFile::open(&dir, key).unwrap();
        for chunk in chunks {
            let pos = chunk.pos();
            let stored = file.read_chunk(pos).unwrap().unwrap();
            let nbt = stored.to_nbt();
            assert_eq!(nbt, chunk.into_nbt());
            assert_eq!(
                nbt.get("rustolia:terrain"),
                Some(&Tag::String("fortresses".into()))
            );
            let Some(Tag::Compound(structures)) = nbt.get("structures") else {
                panic!("missing structures")
            };
            let Some(Tag::Compound(refs)) = structures.get("References") else {
                panic!("missing references")
            };
            assert_eq!(
                refs.get("minecraft:fortress"),
                Some(&Tag::LongArray(vec![source.packed()]))
            );
            let Some(Tag::Compound(starts)) = structures.get("starts") else {
                panic!("missing starts")
            };
            if pos == source {
                let Some(Tag::Compound(start)) = starts.get("minecraft:fortress") else {
                    panic!("missing fortress start")
                };
                let Some(Tag::List(pieces)) = start.get("Children") else {
                    panic!("missing pieces")
                };
                assert_eq!(pieces.len(), 162);
                let flags = |name: &str| {
                    pieces
                        .iter()
                        .filter(
                            |p| matches!(p,Tag::Compound(c) if c.get(name)==Some(&Tag::Byte(1))),
                        )
                        .count()
                };
                assert_eq!(flags("Mob"), 2);
                assert_eq!(flags("Chest"), 0);
            } else {
                assert!(starts.get("minecraft:fortress").is_none());
            }
            match (pos.x, pos.z) {
                (-131, -251) | (-128, -252) => {
                    let (pos, loot_seed) = if pos.x == -131 {
                        ([-2085, 60, -4013], -5537437762589107977)
                    } else {
                        ([-2048, 53, -4023], -3439919615603422057)
                    };
                    let chest = GeneratedChest {
                        pos,
                        loot_table: "minecraft:chests/nether_bridge",
                        loot_seed,
                    };
                    assert_eq!(
                        stored.block_entities().unwrap(),
                        &[Tag::Compound(chest.to_nbt())]
                    );
                }
                (-125, -253) => {
                    assert_eq!(
                        *stored.block(-1998, 83, -4046).unwrap().name(),
                        "minecraft:spawner"
                    );
                    let [Tag::Compound(spawner)] = stored.block_entities().unwrap() else {
                        panic!("missing spawner")
                    };
                    let Some(Tag::Compound(data)) = spawner.get("SpawnData") else {
                        panic!("missing spawn data")
                    };
                    let Some(Tag::Compound(entity)) = data.get("entity") else {
                        panic!("missing entity")
                    };
                    assert_eq!(
                        entity.get("id"),
                        Some(&Tag::String("minecraft:blaze".into()))
                    );
                    assert!(
                        matches!(refs.get("minecraft:nether_fossil"),Some(Tag::LongArray(keys)) if keys.len()==2)
                    );
                }
                (-128, -251) => {
                    assert_eq!(
                        *stored.block(-2040, 74, -4005).unwrap().name(),
                        "minecraft:lava"
                    );
                    let Some(Tag::List(ticks)) = nbt.get("fluid_ticks") else {
                        panic!("missing lava ticks")
                    };
                    let scheduled=ticks.iter().filter(|t|matches!(t,Tag::Compound(tick) if tick.get("i")==Some(&Tag::String("minecraft:lava".into()))
                        && tick.get("x")==Some(&Tag::Int(-2040)) && tick.get("y")==Some(&Tag::Int(74)) && tick.get("z")==Some(&Tag::Int(-4005)) && tick.get("t")==Some(&Tag::Int(0)))).count();
                    assert_eq!(scheduled, 1);
                }
                (-127, -257) => {
                    assert_eq!(
                        *stored.block(-2025, 77, -4097).unwrap().name(),
                        "minecraft:nether_brick_fence"
                    );
                    let Some(Tag::List(sections)) = nbt.get("PostProcessing") else {
                        panic!("missing post-processing")
                    };
                    let Tag::List(list) = &sections[77 >> 4] else {
                        panic!("missing section")
                    };
                    assert!(list.contains(&Tag::Short(
                        ((-2025 & 15) | ((77 & 15) << 4) | ((-4097 & 15) << 8)) as i16
                    )));
                }
                _ => {}
            }
        }
    }
    assert_eq!(
        old,
        generator
            .with_end_cities()
            .unwrap()
            .generate(source)
            .unwrap()
            .into_nbt()
    );
}

// Generate references before starts, including a bridge straddling a region
// boundary. The loot seeds, marker positions and counts come from BastionDump.
fn bastions_survive_anvil(registry: Arc<RegistrySnapshot>, root: &Path) {
    let dir = root.join("bastions");
    std::fs::create_dir(&dir).unwrap();
    let generator = Generator::load(registry, BiomePreset::Nether, 0)
        .unwrap()
        .with_fortresses()
        .unwrap();
    let bridge = ChunkPos::new(-432, -257);
    let previous = generator.generate(bridge).unwrap().into_nbt();
    let generator = generator.with_bastions().unwrap();
    let treasure = ChunkPos::new(-373, -253);
    let stable = ChunkPos::new(-290, -269);
    for (source, region) in [
        (bridge, &[(-433, -256, 0)][..]),
        (bridge, &[(-433, -258, 13), (-432, -257, 0)]),
        (treasure, &[(-372, -255, 1), (-373, -253, 0)]),
        (ChunkPos::new(-395, -259), &[(-395, -261, 11)]),
        (stable, &[(-290, -269, 11)]),
    ] {
        let chunks = region
            .iter()
            .map(|&(x, z, _)| generator.generate(ChunkPos::new(x, z)).unwrap())
            .collect::<Vec<_>>();
        let key = chunks[0].pos().into();
        write_new_chunks(&dir, key, &chunks, Compression::Deflate, 123).unwrap();
        let mut file = RegionFile::open(&dir, key).unwrap();
        for (chunk, &(_, _, count)) in chunks.into_iter().zip(region) {
            let pos = chunk.pos();
            let stored = file.read_chunk(pos).unwrap().unwrap();
            let nbt = stored.to_nbt();
            assert_eq!(nbt, chunk.into_nbt());
            assert_eq!(
                nbt.get("rustolia:terrain"),
                Some(&Tag::String("bastions".into()))
            );
            let Some(Tag::Compound(structures)) = nbt.get("structures") else {
                panic!("missing structures")
            };
            let Some(Tag::Compound(references)) = structures.get("References") else {
                panic!("missing references")
            };
            let name = "minecraft:bastion_remnant";
            assert_eq!(
                references.get(name),
                Some(&Tag::LongArray(vec![source.packed()]))
            );
            assert!(references.get("minecraft:fortress").is_none());
            let Some(Tag::Compound(starts)) = structures.get("starts") else {
                panic!("missing starts")
            };
            if pos == source {
                let Some(Tag::Compound(start)) = starts.get(name) else {
                    panic!("missing bastion start")
                };
                let Some(Tag::List(children)) = start.get("Children") else {
                    panic!("missing pieces")
                };
                let expected = if source == bridge {
                    53
                } else if source == treasure {
                    176
                } else {
                    99
                };
                assert_eq!(children.len(), expected);
                assert!(children.iter().all(|t|matches!(t,Tag::Compound(p) if matches!(p.get("junctions"),Some(Tag::List(j)) if !j.is_empty()))));
            } else {
                assert!(starts.get(name).is_none());
            }
            let requests = match nbt.get("rustolia:pending_structure_spawns") {
                Some(Tag::List(requests)) => requests.as_slice(),
                None => &[],
                _ => panic!("unexpected bastion requests"),
            };
            assert_eq!(requests.len(), count, "{pos:?}");
            let (at, loot_table, loot_seed) = match (pos.x, pos.z) {
                (-433, -258) => (
                    [-6921, 80, -4116],
                    "minecraft:chests/bastion_bridge",
                    8171547969824936372,
                ),
                (-395, -261) => (
                    [-6314, 36, -4165],
                    "minecraft:chests/bastion_other",
                    -7356528663383424620,
                ),
                (-290, -269) => (
                    [-4637, 33, -4290],
                    "minecraft:chests/bastion_hoglin_stable",
                    -4705354940706840936,
                ),
                (-372, -255) => {
                    let [Tag::Compound(request)] = requests else {
                        panic!("missing brute")
                    };
                    assert_eq!(
                        request.get("id"),
                        Some(&Tag::String("minecraft:piglin_brute".into()))
                    );
                    assert_eq!(
                        *stored.block(-5942, 39, -4066).unwrap().name(),
                        "minecraft:spawner"
                    );
                    assert!(stored.block_entities().unwrap().iter().any(|t| {
                        let Tag::Compound(n)=t else {return false};
                        let Some(Tag::Compound(data))=n.get("SpawnData") else {return false};
                        matches!(data.get("entity"),Some(Tag::Compound(e)) if e.get("id")==Some(&Tag::String("minecraft:magma_cube".into())))
                    }));
                    (
                        [-5947, 36, -4067],
                        "minecraft:chests/bastion_treasure",
                        -7577969645936104216,
                    )
                }
                _ => continue,
            };
            let chest = GeneratedChest {
                pos: at,
                loot_table,
                loot_seed,
            };
            assert_eq!(
                *stored.block(at[0], at[1], at[2]).unwrap().name(),
                "minecraft:chest"
            );
            assert!(
                stored
                    .block_entities()
                    .unwrap()
                    .contains(&Tag::Compound(chest.to_nbt()))
            );
        }
    }
    assert_eq!(
        previous,
        generator
            .with_fortresses()
            .unwrap()
            .generate(bridge)
            .unwrap()
            .into_nbt()
    );
}
