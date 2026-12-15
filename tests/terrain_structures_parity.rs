//! Candidate positions, frequency reductions, exclusion and relocation are
//! checked against the compiled server before attempting structure pieces.
use flate2::Crc;
use rustolia::climate::{BiomePreset, Climate, VANILLA_CLIMATE};
use rustolia::nbt::{Tag, write_network};
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::terrain::structure::*;
use rustolia::terrain::{SurfaceChunk, Terrain, VANILLA_TERRAIN};
use std::path::Path;
use std::process::Command;

#[path = "terrain_structures_parity/bastion.rs"]
mod bastion;
#[path = "terrain_structures_parity/city.rs"]
mod city;
#[path = "terrain_structures_parity/fortress.rs"]
mod fortress;

fn generate(script: &str, task: &str) -> String {
    generate_with(["-I", script, task])
}

fn generate_with<'a>(args: impl IntoIterator<Item = &'a str>) -> String {
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-PrustoliaStructureTrace",
        "-PrustoliaTempleTrace",
        "-PrustoliaTemplateTrace",
        "-PrustoliaRuinTrace",
        "-PrustoliaFossilTrace",
        "-PrustoliaCityTrace",
        "-PrustoliaFortressTrace",
        "-PrustoliaBastionTrace",
    ])
    .args(args)
    .output()
    .expect("start Gradle wrapper");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn compare_grid(plan: &StructurePlan<'_>, key: &str, expected_hits: &str, expected_crc: &str) {
    let set = plan.set(key).unwrap();
    let mut crc = Crc::new();
    let mut hits = 0;
    for i in 0i32..2048 {
        let x = (i * 3721 - 900151).rem_euclid(3750001) - 1875000;
        let z = (i * 6571 + 122111).rem_euclid(3750001) - 1875000;
        let source = ChunkPos::new(x, z);
        let pos = plan.potential_chunk(key, source).unwrap();
        let accepted = i32::from(plan.is_candidate(key, pos));
        hits += accepted;
        if source != pos {
            assert!(!plan.is_candidate(key, source));
        }
        let [lx, ly, lz] = set.locate_pos(pos);
        for n in [pos.x, pos.z, lx, ly, lz, accepted] {
            crc.update(&n.to_le_bytes());
        }
    }
    assert_eq!(hits.to_string(), expected_hits, "{key}");
    assert_eq!(crc.sum().to_string(), expected_crc, "{key}");
}

fn hex(data: rustolia::nbt::Compound) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in write_network(&Tag::Compound(data)).unwrap() {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

fn compare_nether_chunk(target: ChunkPos, states: &[u32], hex: &str) {
    use std::io::Read;
    let bytes = hex.as_bytes();
    let packed = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect::<Vec<_>>();
    let mut data = Vec::new();
    flate2::read::ZlibDecoder::new(&packed[..])
        .read_to_end(&mut data)
        .unwrap();
    assert_eq!(data.len(), 16 * 16 * 256 * 4);
    assert_eq!(states.len(), 16 * 16 * 256);
    for (i, (raw, id)) in data.as_chunks::<4>().0.iter().zip(states).enumerate() {
        assert_eq!(
            u32::from_be_bytes(*raw),
            *id,
            "chunk {target:?} at column {}, Y {}",
            i / 256,
            i % 256
        );
    }
}

fn piece(
    registry: &RegistrySnapshot,
    start: BuriedTreasureStart,
    variant: usize,
    crc: &str,
    data: &str,
    chest: &str,
) {
    let id = |name: &str| {
        registry
            .default_block_state(&format!("minecraft:{name}"))
            .unwrap()
    };
    let mut cells = SurfaceChunk {
        states: vec![id("air"); 256 * 384],
        updates: vec![false; 256 * 384],
    };
    let index = |x: usize, y: usize, z: usize| (x + 16 * z) * 384 + y + 64;
    cells.states[index(9, 54, 9)] = id([
        "stone",
        "sandstone",
        "granite",
        "diorite",
        "andesite",
        "gravel",
    ][variant]);
    cells.states[index(9, 55, 9)] = id(["sand", "water", "lava", "gravel", "air", "sand"][variant]);
    if matches!(variant, 0 | 5) {
        cells.states[index(9, 58, 9)] = id("dirt");
    }
    if matches!(variant, 2 | 3) {
        cells.states[index(9, 55, 8)] = id("glass");
    }
    if variant == 3 {
        cells.states[index(9, 55, 10)] = id("glass");
    }
    if variant == 4 {
        cells.states[index(10, 54, 9)] = id("dirt");
    }
    let result = start.place(&mut cells, registry).unwrap();
    let mut checksum = Crc::new();
    for z in 8..=10 {
        for x in 8..=10 {
            let offset = (x + 16 * z) * 384;
            for state in &cells.states[offset..offset + 384] {
                checksum.update(&state.to_le_bytes());
            }
        }
    }
    assert_eq!(
        checksum.sum().to_string(),
        crc,
        "{start:?} variant {variant}"
    );
    assert_eq!(hex(result.structure_nbt()), data);
    assert_eq!(
        result
            .chest
            .map_or_else(|| "-".to_string(), |v| hex(v.to_nbt())),
        chest
    );
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn structure_candidates_match_canvas() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        generate(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
        );
    }
    if !Path::new(VANILLA_CLIMATE).exists() {
        generate(
            "parity/climate/dump.gradle",
            ":canvas-server:rustoliaClimateDump",
        );
    }
    if !Path::new(VANILLA_TERRAIN).exists() {
        generate(
            "parity/terrain/dump.gradle",
            ":canvas-server:rustoliaTerrainDump",
        );
    }
    // Dedicated worlds in the workspace parity suite load the current
    // generation profile, including these catalogs.
    let additional_catalogs = [
        (
            "parity/terrain/trial_chambers.gradle",
            ":canvas-server:rustoliaTrialChamberDump",
        ),
        (
            "parity/terrain/villages.gradle",
            ":canvas-server:rustoliaVillageDump",
        ),
        (
            "parity/terrain/ancient_cities.gradle",
            ":canvas-server:rustoliaAncientCityDump",
        ),
        (
            "parity/terrain/outposts.gradle",
            ":canvas-server:rustoliaOutpostDump",
        ),
        (
            "parity/terrain/abandoned_camps.gradle",
            ":canvas-server:rustoliaAbandonedCampsDump",
        ),
        (
            "parity/terrain/trail_ruins.gradle",
            ":canvas-server:rustoliaTrailRuinsDump",
        ),
        (
            "parity/terrain/mansions.gradle",
            ":canvas-server:rustoliaMansionDump",
        ),
    ];
    generate_with(
        additional_catalogs
            .iter()
            .flat_map(|&(script, _)| ["-I", script])
            .chain(additional_catalogs.iter().map(|&(_, task)| task)),
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let terrain = Terrain::load(VANILLA_TERRAIN).unwrap();
    let climate = Climate::load(VANILLA_CLIMATE, &registry).unwrap();
    let trace = generate(
        "parity/terrain/structures.gradle",
        ":canvas-server:rustoliaStructureDump",
    );
    let catalog = StructureCatalog::load(VANILLA_STRUCTURES, &registry).unwrap();
    let mut invalid = std::fs::read(VANILLA_STRUCTURES).unwrap();
    invalid[17] ^= 1;
    assert!(StructureCatalog::from_bytes(&invalid, &registry).is_err());
    let mut counts = [0; 8];
    let mut plan = None;
    let mut seed = 0;
    let mut sampler = None;
    let mut start = None;
    let mut hut = None;
    for line in trace.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        let number = |s: &str| s.parse::<i32>().unwrap();
        match fields.as_slice() {
            ["PLAN", name, value, custom, x, z, ox, oz] => {
                let (preset, sets) = match *name {
                    "minecraft:overworld" => (BiomePreset::Overworld, 18),
                    "minecraft:large_biomes" => (BiomePreset::LargeBiomes, 18),
                    "minecraft:amplified" => (BiomePreset::Amplified, 18),
                    "minecraft:nether" => (BiomePreset::Nether, 3),
                    "minecraft:end" => (BiomePreset::End, 1),
                    _ => panic!("{line}"),
                };
                seed = value.parse().unwrap();
                sampler = Some(terrain.sampler(preset, seed));
                let next = if *custom == "true" {
                    catalog.plan_with(
                        &climate,
                        preset,
                        seed,
                        StructureSeeds {
                            salts: [("minecraft:villages".to_string(), -71234)].into(),
                            mineshaft: Some(-992),
                            buried_treasure: Some(44177),
                            stronghold: Some(-125),
                        },
                    )
                } else {
                    catalog.plan(&climate, preset, seed)
                };
                assert_eq!(next.sets().len(), sets);
                assert_eq!(next.spawn_target(), [number(x), 0, number(z)], "{line}");
                assert_eq!(
                    next.origin(),
                    ChunkPos::new(number(ox), number(oz)),
                    "{line}"
                );
                assert!(next.set("minecraft:missing").is_none());
                plan = Some(next);
                counts[0] += 1;
            }
            ["GRID", key, hits, crc] => {
                let plan = plan.as_ref().unwrap();
                compare_grid(plan, key, hits, crc);
                counts[1] += 1;
            }
            ["RING", key, x, z] => {
                let plan = plan.as_ref().unwrap();
                let expected = ChunkPos::new(number(x), number(z));
                let positions = plan.ring_positions(key).unwrap();
                assert_eq!(positions.len(), 128);
                assert_eq!(
                    positions[counts[2] % 128],
                    expected,
                    "ring index {}",
                    counts[2]
                );
                assert!(plan.is_candidate(key, expected));
                let candidates = plan.candidates(expected);
                let stronghold = candidates.iter().find(|c| c.set.name == *key).unwrap();
                assert_eq!(stronghold.attempts[0].name, "minecraft:stronghold");
                counts[2] += 1;
            }
            ["ORDER", key, x, z, order @ ..] => {
                let set = plan.as_ref().unwrap().set(key).unwrap();
                let attempts = set.attempt_order(seed, ChunkPos::new(number(x), number(z)));
                assert_eq!(
                    attempts.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
                    order
                );
                counts[3] += 1;
            }
            ["START", x, z, data] => {
                let pos = ChunkPos::new(number(x), number(z));
                let plan = plan.as_ref().unwrap();
                assert!(plan.is_candidate("minecraft:buried_treasures", pos));
                start = plan
                    .buried_treasure_start(sampler.as_ref().unwrap(), pos)
                    .unwrap();
                assert_eq!(
                    start.map_or_else(|| "-".to_string(), |v| hex(v.to_nbt())),
                    *data,
                    "{line}"
                );
                counts[4] += 1;
            }
            ["PIECE", variant, crc, data, chest] => {
                piece(
                    &registry,
                    start.unwrap(),
                    variant.parse().unwrap(),
                    crc,
                    data,
                    chest,
                );
                counts[5] += 1;
            }
            ["HUT", x, z, data] => {
                let pos = ChunkPos::new(number(x), number(z));
                let plan = plan.as_ref().unwrap();
                assert!(plan.is_candidate("minecraft:swamp_huts", pos));
                hut = plan
                    .swamp_hut_start(sampler.as_ref().unwrap(), pos)
                    .unwrap();
                assert_eq!(hex(hut.unwrap().to_nbt()), *data, "{line}");
                counts[6] += 1;
            }
            ["HOUSE", variant, crc, data, x, y, z, posts @ ..] => {
                let mut cells = marsh(&registry, number(variant));
                let house = hut.unwrap().place(&mut cells, &registry).unwrap();
                assert_eq!(hex(house.to_nbt()), *data);
                let mut sum = Crc::new();
                for id in cells.states {
                    sum.update(&id.to_le_bytes());
                }
                assert_eq!(sum.sum().to_string(), *crc, "{line}");
                let block = [number(x), number(y), number(z)];
                assert_eq!(
                    house.spawn_requests,
                    ["minecraft:witch", "minecraft:cat"].map(|id| StructureSpawn { id, block })
                );
                let packed = house
                    .post_processing
                    .iter()
                    .map(|&[x, y, z]| {
                        ((i64::from(x) << 38)
                            | ((i64::from(z) & 0x3ff_ffff) << 12)
                            | i64::from(y & 4095))
                        .to_string()
                    })
                    .collect::<Vec<_>>();
                assert_eq!(packed, posts);
                counts[7] += 1;
            }
            _ => {}
        }
    }
    assert_eq!(counts, [7, 89, 256, 96, 30, 72, 12, 36]);
    compare_temples(&registry, &climate, &terrain, &catalog);
    compare_templates(&registry, &climate, &terrain, catalog);
    city::compare(&registry, &climate, &terrain);
    fortress::compare(&registry, &climate, &terrain);
    bastion::compare(&registry, &climate, &terrain);
}

fn marsh(registry: &RegistrySnapshot, variant: i32) -> SurfaceChunk {
    let state = |key: &str| {
        registry
            .default_block_state(&format!("minecraft:{key}"))
            .unwrap()
    };
    let mut cells = SurfaceChunk {
        states: vec![state("air"); 256 * 384],
        updates: vec![false; 256 * 384],
    };
    for z in 0usize..16 {
        for x in 0..16 {
            let base = match variant {
                0 => 52 + (x + z) % 4,
                1 => 57 + (x + 3 * z) % 10,
                2 => 316,
                _ => unreachable!(),
            };
            let mut set = |y, name: &str| cells.states[(x + 16 * z) * 384 + y + 64] = state(name);
            set(base, "dirt");
            if variant == 0 {
                for y in base + 1..=62 {
                    set(y, "water");
                }
                set(base + 1, "seagrass");
            } else if variant == 1 {
                set(base + 1, "glow_lichen");
                set(80, "oak_leaves");
            }
        }
    }
    cells
}

fn compare_temples(
    registry: &RegistrySnapshot,
    climate: &Climate,
    terrain: &Terrain,
    structures: &StructureCatalog,
) {
    let trace = generate(
        "parity/terrain/temples.gradle",
        ":canvas-server:rustoliaTempleDump",
    );
    let catalog = TempleCatalog::load(VANILLA_TEMPLES, registry).unwrap();
    let mut start = None;
    let mut results = Vec::new();
    let mut chunks = Vec::new();
    let mut counts = [0; 2];
    let mut containers = 0;
    for line in trace.lines() {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        match fields.as_slice() {
            ["TEMPLE", name, seed, x, z, data] => {
                let source = ChunkPos::new(x.parse().unwrap(), z.parse().unwrap());
                let seed = seed.parse().unwrap();
                let kind = match *name {
                    "jungle" => TempleKind::Jungle,
                    "desert" => TempleKind::Desert,
                    _ => panic!("{line}"),
                };
                let preset = BiomePreset::Overworld;
                let sampler = terrain.sampler(preset, seed);
                let plan = structures.plan(climate, preset, seed);
                let selected = plan.temple_start(&sampler, source, kind).unwrap().unwrap();
                assert_eq!(hex(selected.to_nbt()), *data, "{line}");
                start = Some(selected);
                counts[0] += 1;
            }
            ["SLICE", variant, index, crc, draws, tag, entities @ ..] => {
                let i = index.parse::<usize>().unwrap();
                let start = start.unwrap();
                if i == 0 {
                    chunks = temple_patch(registry, start.kind(), variant.parse().unwrap());
                    results = start.place(&catalog, registry, &mut chunks).unwrap();
                }
                let slice: &TempleSlice = &results[i];
                let mut sum = Crc::new();
                for id in &chunks[i].states {
                    sum.update(&id.to_le_bytes());
                }
                assert_eq!(hex(slice.start.clone()), *tag, "{start:?} {variant} {i}");
                assert_eq!(
                    slice.random_draws.to_string(),
                    *draws,
                    "{start:?} {variant} {i}"
                );
                let actual = slice
                    .containers
                    .iter()
                    .map(|c| hex(c.to_nbt()))
                    .collect::<Vec<_>>();
                assert_eq!(actual, entities, "{start:?} {variant} {i}");
                assert_eq!(sum.sum().to_string(), *crc, "{start:?} {variant} {i}");
                containers += entities.len();
                counts[1] += 1;
            }
            _ => {}
        }
    }
    assert_eq!(counts, [24, 180]);
    assert_eq!(containers, 542);
}

fn temple_patch(
    registry: &RegistrySnapshot,
    kind: TempleKind,
    variant: usize,
) -> Vec<SurfaceChunk> {
    let id = |name: &str| {
        registry
            .default_block_state(&format!("minecraft:{name}"))
            .unwrap()
    };
    let (air, dirt, leaves) = (id("air"), id("dirt"), id("oak_leaves"));
    let count = if kind == TempleKind::Jungle { 1 } else { 4 };
    let mut chunks = vec![
        SurfaceChunk {
            states: vec![air; 384 * 256],
            updates: vec![false; 384 * 256]
        };
        count
    ];
    for (i, chunk) in chunks.iter_mut().enumerate() {
        for z in 0..16 {
            for x in 0..16 {
                let offset = (x + z * 16) * 384 + 64;
                let (x, z) = (x + (i & 1) * 16, z + (i >> 1) * 16);
                let top = match variant {
                    0 => 65,
                    1 => 68 + (x + z * 3) % 11,
                    2 => 316,
                    _ => unreachable!(),
                };
                for y in top - 17..=top {
                    if variant != 1 || y >= 68 || (x + y + z) % 5 != 1 {
                        chunk.states[offset + y] = dirt;
                    }
                }
                if variant == 1 {
                    chunk.states[offset + 81] = leaves;
                }
            }
        }
    }
    chunks
}

fn compare_templates(
    registry: &RegistrySnapshot,
    climate: &Climate,
    terrain: &Terrain,
    structures: StructureCatalog,
) {
    let trace = generate(
        "parity/terrain/templates.gradle",
        ":canvas-server:rustoliaTemplateDump",
    );
    let mut bytes = std::fs::read(VANILLA_TEMPLATES).unwrap();
    let templates = TemplateCatalog::from_bytes(&bytes, registry).unwrap();
    // Corrupt a palette reference while retaining a valid envelope and CRC.
    bytes[16] ^= 1;
    assert!(TemplateCatalog::from_bytes(&bytes, registry).is_err());
    bytes[16] ^= 1;
    let index = bytes.windows(7).position(|w| w == b"\0\x05state").unwrap() + 7;
    bytes[index..index + 4].copy_from_slice(&(-1i32).to_be_bytes());
    let mut checksum = Crc::new();
    let (data, trailer) = bytes.split_last_chunk_mut::<4>().unwrap();
    checksum.update(data);
    *trailer = checksum.sum().to_be_bytes();
    assert!(TemplateCatalog::from_bytes(&bytes, registry).is_err());

    let structures = structures.with_templates(templates);
    assert_eq!(
        compare_template_trace(&trace, registry, climate, terrain, &structures),
        [141, 429, 324, 22797, 48, 0]
    );
    let trace = generate(
        "parity/terrain/ruins.gradle",
        ":canvas-server:rustoliaRuinDump",
    );
    let ruins = RuinCatalog::load(VANILLA_RUINS, registry).unwrap();
    let structures = structures.with_ruins(ruins);
    assert_eq!(
        compare_template_trace(&trace, registry, climate, terrain, &structures),
        [96, 420, 1778, 11106, 405, 18236]
    );
    let trace = generate(
        "parity/terrain/fossils.gradle",
        ":canvas-server:rustoliaFossilDump",
    );
    let fossils = FossilCatalog::load(VANILLA_FOSSILS, registry).unwrap();
    let structures = structures.with_fossils(fossils);
    compare_fossil_noise(&trace, registry, climate, terrain, &structures);
    assert_eq!(
        compare_template_trace(&trace, registry, climate, terrain, &structures),
        [28, 186, 0, 0, 0, 0]
    );
}

fn compare_fossil_noise(
    trace: &str,
    registry: &RegistrySnapshot,
    climate: &Climate,
    terrain: &Terrain,
    structures: &StructureCatalog,
) {
    let mut totals = [0usize; 4];
    let mut references = [0usize; 4];
    for seed in [0, -123456789, i64::MAX] {
        let sampler = terrain.sampler(BiomePreset::Nether, seed);
        let plan = structures.plan(climate, BiomePreset::Nether, seed);
        for line in trace.lines().filter(|s| {
            s.starts_with("FLOOR ")
                || s.starts_with("BEARD ")
                || s.starts_with("NEAR ")
                || s.starts_with("COMBINED ")
        }) {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            let [key, world, x, z, values @ ..] = fields.as_slice() else {
                panic!("{line}")
            };
            if world.parse::<i64>().unwrap() != seed {
                continue;
            }
            let chunk = ChunkPos::new(x.parse().unwrap(), z.parse().unwrap());
            let start = plan.nether_fossil_start(&sampler, chunk).unwrap();
            if *key == "FLOOR" {
                let [expected] = values else { panic!("{line}") };
                totals[usize::from(start.is_some())] += 1;
                let actual = start.map(|s| hex(s.to_nbt())).unwrap_or_else(|| "-".into());
                assert_eq!(actual, *expected, "{line}");
                continue;
            }
            if *key == "NEAR" {
                let refs = plan.nether_fossils_in_chunk(&sampler, chunk).unwrap();
                let ids = refs
                    .iter()
                    .map(|s| s.source().packed().to_string())
                    .collect::<Vec<_>>();
                assert_eq!(ids, values, "{line}");
                references[ids.len()] += 1;
                continue;
            }
            let [adjustment, density, blocks] = values else {
                panic!("{line}")
            };
            let beard = if *key == "BEARD" {
                totals[2] += 1;
                start.unwrap().beardifier()
            } else {
                totals[3] += 1;
                plan.fossil_beardifier(&sampler, chunk).unwrap()
            };
            let mut crc = Crc::new();
            for z in 0..16 {
                for x in 0..16 {
                    for y in 0..128 {
                        let sample = beard.sample([chunk.x * 16 + x, y, chunk.z * 16 + z]);
                        crc.update(&sample.to_le_bytes());
                    }
                }
            }
            assert_eq!(crc.sum().to_string(), *adjustment, "{line}");
            let mut crc = Crc::new();
            for value in beard.density_chunk(&sampler, chunk) {
                crc.update(&value.to_le_bytes());
            }
            assert_eq!(crc.sum().to_string(), *density, "{line}");
            let mut crc = Crc::new();
            for cell in sampler.base_chunk_with_beardifier(chunk.x, chunk.z, &beard) {
                crc.update(
                    &registry
                        .default_block_state(cell.block.name())
                        .unwrap()
                        .to_le_bytes(),
                );
            }
            assert_eq!(crc.sum().to_string(), *blocks, "{line}");
        }
    }
    assert_eq!(totals, [330, 54, 14, 42]);
    assert_eq!(references, [1, 24, 15, 2]);
    assert_eq!(trace.lines().filter(|s| s.starts_with("DRIED ")).count(), 6);
}

fn compare_template_trace(
    trace: &str,
    registry: &RegistrySnapshot,
    climate: &Climate,
    terrain: &Terrain,
    structures: &StructureCatalog,
) -> [usize; 6] {
    use rustolia::nbt::{Limits, read_network};
    let mut lines = trace.lines().filter(|s| {
        ["TEMPLATE ", "HULL ", "WATER ", "MOBS ", "FALL "]
            .iter()
            .any(|prefix| s.starts_with(prefix))
    });
    let air = registry.default_block_state("minecraft:air").unwrap();
    let dirt = registry.default_block_state("minecraft:dirt").unwrap();
    let water = registry.default_block_state("minecraft:water").unwrap();
    let netherrack = registry
        .default_block_state("minecraft:netherrack")
        .unwrap();
    let mut counts = [0; 6];
    while let Some(line) = lines.next() {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        let ["TEMPLATE", kind, seed, x, z, variant, data] = fields.as_slice() else {
            panic!("{line}")
        };
        let seed = seed.parse().unwrap();
        let source = ChunkPos::new(x.parse().unwrap(), z.parse().unwrap());
        let preset = if *kind == "5" {
            BiomePreset::Nether
        } else {
            BiomePreset::Overworld
        };
        let terrain = terrain.sampler(preset, seed);
        let plan = structures.plan(climate, preset, seed);
        let selected = match *kind {
            "0" => plan.igloo_start(&terrain, source),
            "1" | "2" => plan.shipwreck_start(&terrain, source),
            "3" | "4" => plan.ocean_ruin_start(&terrain, source),
            "5" => plan.nether_fossil_start(&terrain, source),
            _ => unreachable!(),
        }
        .unwrap()
        .unwrap();
        assert_eq!(hex(selected.to_nbt()), *data, "{line}");
        let base = |[x, y, z]: [i32; 3]| {
            let (x, z) = (x - (source.x << 4), z - (source.z << 4));
            let top = match *variant {
                "0" => 65,
                "1" => 68 + (x + 3 * z).rem_euclid(11),
                "2" => 44 + (x - z).rem_euclid(5),
                "3" => return air,
                "4" => return netherrack,
                _ => unreachable!(),
            };
            if y <= top {
                dirt
            } else if *variant == "2" && y < 63 {
                water
            } else {
                air
            }
        };
        counts[0] += 1;
        let slices = selected.place(registry, base).unwrap();
        for slice in slices {
            let row = lines.next().unwrap().split_whitespace().collect::<Vec<_>>();
            let ["HULL", x, z, crc, draws, tag, entities @ ..] = row.as_slice() else {
                panic!("expected placement")
            };
            let chunk = ChunkPos::new(x.parse().unwrap(), z.parse().unwrap());
            assert_eq!(slice.chunk, chunk);
            assert_eq!(slice.random_draws.to_string(), *draws);
            assert_eq!(hex(slice.start), *tag);
            let mut cells = Vec::with_capacity(256 * 384);
            for dz in 0..16 {
                for dx in 0..16 {
                    for y in -64..320 {
                        cells.push(base([(chunk.x << 4) + dx, y, (chunk.z << 4) + dz]));
                    }
                }
            }
            for ([x, y, z], id) in slice.blocks {
                assert_eq!((x >> 4, z >> 4), (chunk.x, chunk.z));
                cells[((x & 15) + 16 * (z & 15)) as usize * 384 + (y + 64) as usize] = id;
            }
            let mut sum = Crc::new();
            for id in cells {
                sum.update(&id.to_le_bytes());
            }
            assert_eq!(
                sum.sum().to_string(),
                *crc,
                "{source:?} {variant} {chunk:?}"
            );
            assert_eq!(
                slice
                    .block_entities
                    .into_iter()
                    .map(|entity| hex(entity.data))
                    .collect::<Vec<_>>(),
                entities
            );
            let mut water = lines.next().unwrap().split_whitespace();
            assert_eq!(water.next(), Some("WATER"));
            assert_eq!(
                slice
                    .water_ticks
                    .iter()
                    .map(|[x, y, z]| format!("{x},{y},{z}"))
                    .collect::<Vec<_>>(),
                water.collect::<Vec<_>>()
            );
            let mut mobs = lines.next().unwrap().split_whitespace();
            assert_eq!(mobs.next(), Some("MOBS"));
            let requests = mobs
                .map(|hex| {
                    let bytes = hex
                        .as_bytes()
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|pair| {
                            u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()
                        })
                        .collect::<Vec<_>>();
                    read_network(&bytes, Limits::default()).unwrap()
                })
                .collect::<Vec<_>>();
            assert_eq!(
                slice
                    .pending_spawns
                    .into_iter()
                    .map(Tag::Compound)
                    .collect::<Vec<_>>(),
                requests
            );
            counts[1] += 1;
            counts[2] += entities.len();
            counts[3] += slice.water_ticks.len();
            counts[4] += requests.len();
            if matches!(*kind, "3" | "4") {
                let mut ticks = lines.next().unwrap().split_whitespace();
                assert_eq!(ticks.next(), Some("FALL"));
                let actual = slice
                    .block_ticks
                    .iter()
                    .map(|t| {
                        let [x, y, z] = t.pos;
                        assert_eq!(t.priority, 0);
                        format!("{x},{y},{z},{},{}", t.id, t.delay)
                    })
                    .collect::<Vec<_>>();
                assert_eq!(actual, ticks.collect::<Vec<_>>());
                counts[5] += actual.len();
            }
        }
    }
    counts
}
