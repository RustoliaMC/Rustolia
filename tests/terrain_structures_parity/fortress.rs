use super::*;
use rustolia::terrain::BaseBlock;
use std::collections::BTreeMap;

fn positions(points: impl Iterator<Item = [i32; 3]>) -> String {
    points
        .map(|[x, y, z]| format!("{x},{y},{z}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn compare(registry: &RegistrySnapshot, climate: &Climate, terrain: &Terrain) {
    let trace = generate(
        "parity/terrain/fortresses.gradle",
        ":canvas-server:rustoliaFortressDump",
    );
    let mut bytes = std::fs::read(VANILLA_FORTRESSES).unwrap();
    let fortresses = FortressCatalog::from_bytes(&bytes, registry).unwrap();
    bytes[31] ^= 1;
    assert!(FortressCatalog::from_bytes(&bytes, registry).is_err());
    bytes[31] ^= 1;
    let first = bytes.windows(3).position(|s| s == b"[45").unwrap();
    bytes[first + 1..first + 3].copy_from_slice(b"99");
    let mut crc = Crc::new();
    let (data, tail) = bytes.split_last_chunk_mut::<4>().unwrap();
    crc.update(data);
    *tail = crc.sum().to_be_bytes();
    assert!(FortressCatalog::from_bytes(&bytes, registry).is_err());
    let catalog = StructureCatalog::load(VANILLA_STRUCTURES, registry)
        .unwrap()
        .with_fortresses(fortresses);
    let states = [
        BaseBlock::Air,
        BaseBlock::Stone,
        BaseBlock::Netherrack,
        BaseBlock::Water,
        BaseBlock::Lava,
        BaseBlock::EndStone,
    ]
    .map(|b| registry.default_block_state(b.name()).unwrap());
    let mut results = [0; 10];
    let mut samples = BTreeMap::new();
    let mut lines = trace
        .lines()
        .filter(|l| {
            ["SITE ", "SLICE ", "POSTS ", "LAVA ", "ENTITIES ", "FINAL "]
                .iter()
                .any(|p| l.starts_with(p))
        })
        .peekable();
    while let Some(line) = lines.next() {
        let f = line.split_ascii_whitespace().collect::<Vec<_>>();
        assert_eq!(f[0], "SITE");
        let seed = f[1].parse::<i64>().unwrap();
        let pos = ChunkPos::new(f[2].parse().unwrap(), f[3].parse().unwrap());
        let (plan, sampler) = samples.entry(seed).or_insert_with(|| {
            (
                catalog.plan(climate, BiomePreset::Nether, seed),
                terrain.sampler(BiomePreset::Nether, seed),
            )
        });
        assert!(plan.is_candidate("minecraft:nether_complexes", pos));
        let start = plan.fortress_start(sampler, pos).unwrap();
        results[0] += 1;
        if f[10] == "-" {
            assert!(start.is_none(), "bastion {seed} {pos:?}");
            continue;
        }
        let start = start.unwrap_or_else(|| panic!("missing fortress {seed} {pos:?}"));
        assert_eq!(f[10], hex(start.to_nbt()), "layout {seed} {pos:?}");
        results[1] += 1;
        results[2] += usize::from(f[4] == "bastion_remnant,fortress");
        results[3] += f[5].parse::<usize>().unwrap();
        if !lines.peek().is_some_and(|l| l.starts_with("SLICE ")) {
            continue;
        }
        let [nw, se] = start.chunk_bounds();
        let mut chunks = BTreeMap::new();
        for z in nw.z - 1..=se.z + 1 {
            for x in nw.x - 1..=se.x + 1 {
                let mut cells = vec![states[0]; 256 * 256];
                for (i, c) in sampler.base_chunk(x, z).iter().enumerate() {
                    cells[(i / 128) * 256 + i % 128] = states[c.block as usize];
                }
                chunks.insert(ChunkPos::new(x, z), cells);
            }
        }
        let index = |[x, y, z]: [i32; 3]| ((((z & 15) * 16 + (x & 15)) * 256) + y) as usize;
        let mut completed = None;
        for z in nw.z..=se.z {
            for x in nw.x..=se.x {
                let chunk = ChunkPos::new(x, z);
                let slice = start
                    .place_chunk(registry, chunk, |p| {
                        chunks[&ChunkPos::new(p[0] >> 4, p[2] >> 4)][index(p)]
                    })
                    .unwrap();
                let cells = chunks.get_mut(&chunk).unwrap();
                let t = slice.template;
                for (p, id) in t.blocks {
                    assert_eq!(chunk, ChunkPos::new(p[0] >> 4, p[2] >> 4));
                    cells[index(p)] = id;
                }
                let mut crc = Crc::new();
                for part in cells.as_chunks::<1024>().0 {
                    let mut buffer = [0; 4096];
                    for (bytes, id) in buffer.as_chunks_mut::<4>().0.iter_mut().zip(part) {
                        bytes.copy_from_slice(&id.to_le_bytes());
                    }
                    crc.update(&buffer);
                }
                assert_eq!(
                    lines.next().unwrap(),
                    format!("SLICE {x} {z} {} {}", t.random_draws, crc.sum()),
                    "fortress {pos:?} {seed}"
                );
                assert_eq!(
                    lines.next().unwrap(),
                    format!("POSTS {}", positions(slice.post_processing.iter().copied()))
                );
                assert_eq!(
                    lines.next().unwrap(),
                    format!("LAVA {}", positions(slice.lava_ticks.iter().map(|t| t.pos)))
                );
                results[4] += 1;
                results[5] += t.random_draws as usize;
                results[6] += slice.post_processing.len();
                results[7] += slice.lava_ticks.len();
                let entities = t
                    .block_entities
                    .into_iter()
                    .map(|e| {
                        match e.block.as_str() {
                            "minecraft:chest" => results[8] += 1,
                            "minecraft:spawner" => results[9] += 1,
                            _ => panic!("unexpected block entity"),
                        }
                        hex(e.data)
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    lines.next().unwrap(),
                    format!("ENTITIES {}", entities.join(" ")),
                    "entity {chunk:?}"
                );
                if chunk == pos {
                    completed = Some(t.start);
                }
            }
        }
        assert_eq!(
            lines.next().unwrap(),
            format!("FINAL {}", hex(completed.unwrap()))
        );
    }
    assert_eq!(results, [96, 46, 13, 5596, 477, 1946, 4903, 6, 19, 6]);
    drop(samples);
    compare_overlaps(
        registry,
        climate,
        terrain,
        catalog,
        states,
        &trace,
        StructureProfile::Fortresses,
    );
}

pub(super) fn compare_overlaps(
    registry: &RegistrySnapshot,
    climate: &Climate,
    terrain: &Terrain,
    catalog: StructureCatalog,
    states: [u32; 6],
    trace: &str,
    profile: StructureProfile,
) {
    use rustolia::chunk_wire::ChunkIds;
    use rustolia::terrain::{CarvedVolume, TerrainDecorator, VANILLA_END_FEATURES};
    use std::sync::Arc;
    if !Path::new(VANILLA_END_FEATURES).is_file() {
        generate(
            "parity/terrain/end_features.gradle",
            ":canvas-server:rustoliaEndFeatureDump",
        );
    }
    let catalog = catalog.with_fossils(FossilCatalog::load(VANILLA_FOSSILS, registry).unwrap());
    let plan = catalog.plan(climate, BiomePreset::Nether, 0);
    let sampler = terrain.sampler(BiomePreset::Nether, 0);
    let features =
        TerrainDecorator::load_end_features(VANILLA_END_FEATURES, registry, BiomePreset::Nether, 0)
            .unwrap();
    // Supply actual seeded Nether noise. Isolate the structural pass by
    // silencing biome-decorated features in the grid only. Structure starts
    // still use the plan's seeded Nether biome resolver.
    let empty = registry.biome_id("minecraft:the_void").unwrap();
    let load = |x, z| {
        let volume = sampler.base_chunk(x, z);
        Ok(Arc::new(CarvedVolume {
            cells: SurfaceChunk {
                states: volume.iter().map(|v| states[v.block as usize]).collect(),
                updates: volume.iter().map(|v| v.schedule_fluid_update).collect(),
            },
            biomes: vec![[empty; 64]; 16],
        }))
    };
    let mut cases = 0;
    let mut posts = 0;
    let mixed = profile == StructureProfile::Bastions;
    let prefix = if mixed { "MIXED " } else { "OVERLAP " };
    for row in trace.lines().filter_map(|s| s.strip_prefix(prefix)) {
        let mut fields = row.splitn(6, ' ');
        let x = fields.next().unwrap().parse().unwrap();
        let z = fields.next().unwrap().parse().unwrap();
        let target = ChunkPos::new(x, z);
        let (volume, _, structures) = features
            .decorate_structure_target(target, load, &plan, &sampler, registry, profile)
            .unwrap();
        let [first, second] = structures.templates.as_slice() else {
            panic!("missing two structure references at {target:?}")
        };
        let refs = format!("{},{}", first.source.packed(), second.source.packed());
        assert_eq!(fields.next().unwrap(), refs);
        assert_eq!(second.kind, TemplateKind::Fortress);
        assert!(!first.blocks.is_empty() && !second.blocks.is_empty());
        if mixed {
            assert_eq!(first.kind, TemplateKind::Bastion);
            let draws = format!("{},{}", first.random_draws, second.random_draws);
            assert_eq!(fields.next().unwrap(), draws);
            let initial = first.blocks.iter().copied().collect::<BTreeMap<_, _>>();
            assert!(
                second
                    .blocks
                    .iter()
                    .any(|(pos, id)| initial.get(pos).is_some_and(|old| old != id))
            );
        } else {
            assert_eq!(first.kind, TemplateKind::Fortress);
            assert!(first.block_entities.is_empty() && second.block_entities.is_empty());
            assert_eq!(fields.next().unwrap(), second.random_draws.to_string());
            assert!(volume.fluid_ticks.is_empty());
        }
        compare_nether_chunk(target, &volume.volume.cells.states, fields.next().unwrap());
        assert_eq!(
            fields.next().unwrap(),
            positions(volume.post_processing.iter().copied())
        );
        posts += volume.post_processing.len();
        cases += 1;
    }
    assert_eq!((cases, posts), if mixed { (5, 93) } else { (4, 156) });
}
