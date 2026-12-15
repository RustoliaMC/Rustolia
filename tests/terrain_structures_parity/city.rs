use super::*;
use rustolia::terrain::BaseBlock;
use std::collections::BTreeMap;

pub(super) fn compare(registry: &RegistrySnapshot, climate: &Climate, terrain: &Terrain) {
    let trace = generate(
        "parity/terrain/cities.gradle",
        ":canvas-server:rustoliaCityDump",
    );
    let mut bytes = std::fs::read(VANILLA_CITIES).unwrap();
    let cities = CityCatalog::from_bytes(&bytes, registry).unwrap();
    bytes[21] ^= 1;
    assert!(CityCatalog::from_bytes(&bytes, registry).is_err());
    bytes[21] ^= 1;
    let index = bytes.windows(7).position(|w| w == b"\0\x05state").unwrap() + 7;
    bytes[index..index + 4].copy_from_slice(&(-1i32).to_be_bytes());
    let mut crc = Crc::new();
    let (data, tail) = bytes.split_last_chunk_mut::<4>().unwrap();
    crc.update(data);
    *tail = crc.sum().to_be_bytes();
    assert!(CityCatalog::from_bytes(&bytes, registry).is_err());
    let catalog = StructureCatalog::load(VANILLA_STRUCTURES, registry)
        .unwrap()
        .with_end_cities(cities);
    let stone = registry.default_block_state("minecraft:end_stone").unwrap();
    let air = registry.default_block_state("minecraft:air").unwrap();
    let mut counts = [0; 6];
    let mut lines = trace.lines().filter(|s| {
        ["SITE ", "CITY ", "SLICE ", "ENTITIES ", "SPAWNS "]
            .iter()
            .any(|prefix| s.starts_with(prefix))
    });
    let mut cases = BTreeMap::new();
    while let Some(row) = lines.next() {
        let fields = row.split_ascii_whitespace().collect::<Vec<_>>();
        let [kind, seed, x, z, expected] = fields[..] else {
            panic!("unexpected city row")
        };
        let seed = seed.parse::<i64>().unwrap();
        let pos = ChunkPos::new(x.parse().unwrap(), z.parse().unwrap());
        let (plan, sampler) = cases.entry(seed).or_insert_with(|| {
            (
                catalog.plan(climate, BiomePreset::End, seed),
                terrain.sampler(BiomePreset::End, seed),
            )
        });
        assert!(plan.is_candidate("minecraft:end_cities", pos));
        let start = plan.end_city_start(sampler, pos).unwrap();
        if kind == "SITE" {
            counts[0] += 1;
        }
        if expected == "-" {
            assert!(start.is_none(), "unexpected city {pos:?} {seed}");
            counts[1] += 1;
            continue;
        }
        let start = start.unwrap_or_else(|| panic!("missing city {pos:?} {seed}"));
        let actual = hex(start.to_nbt());
        assert_eq!(expected, actual, "layout {pos:?} {seed}");
        if kind == "SITE" {
            continue;
        }
        assert_eq!(kind, "CITY");
        counts[2] += 1;
        let [nw, se] = start.chunk_bounds();
        // Each slice starts with actual End terrain. Include a one-chunk
        // border for shape updates touching the outside of the city.
        let mut columns = BTreeMap::new();
        for z in nw.z - 1..=se.z + 1 {
            for x in nw.x - 1..=se.x + 1 {
                let mut states = vec![air; 256 * 256];
                for (i, c) in sampler.base_chunk(x, z).iter().enumerate() {
                    states[(i / 128) * 256 + i % 128] = match c.block {
                        BaseBlock::Air => air,
                        BaseBlock::EndStone => stone,
                        _ => panic!("unexpected End terrain"),
                    };
                }
                columns.insert(ChunkPos::new(x, z), states);
            }
        }
        let index = |[x, y, z]: [i32; 3]| (((z & 15) * 16 + (x & 15)) * 256 + y) as usize;
        let slices = start
            .place(registry, |p| {
                if (0..256).contains(&p[1]) {
                    columns[&ChunkPos::new(p[0] >> 4, p[2] >> 4)][index(p)]
                } else {
                    air
                }
            })
            .unwrap();
        for slice in slices {
            let chunk = slice.chunk;
            assert_eq!(slice.start, start.to_nbt());
            let states = columns.get_mut(&chunk).unwrap();
            for (p, id) in slice.blocks {
                assert_eq!(ChunkPos::new(p[0] >> 4, p[2] >> 4), chunk);
                states[index(p)] = id;
            }
            let mut crc = Crc::new();
            for part in states.as_chunks::<1024>().0 {
                let mut buffer = [0; 4096];
                for (bytes, id) in buffer.as_chunks_mut::<4>().0.iter_mut().zip(part) {
                    *bytes = id.to_le_bytes();
                }
                crc.update(&buffer);
            }
            let expected = lines.next().unwrap();
            assert_eq!(
                expected,
                format!(
                    "SLICE {} {} {} {}",
                    chunk.x,
                    chunk.z,
                    slice.random_draws,
                    crc.sum()
                ),
                "city {pos:?} {seed}"
            );
            let entities = slice
                .block_entities
                .into_iter()
                .map(|b| hex(b.data))
                .collect::<Vec<_>>();
            let spawns = slice
                .pending_spawns
                .into_iter()
                .map(hex)
                .collect::<Vec<_>>();
            counts[3] += 1;
            counts[4] += entities.len();
            counts[5] += spawns.len();
            assert_eq!(
                lines.next().unwrap(),
                format!("ENTITIES {}", entities.join(" ")),
                "entities {chunk:?}"
            );
            assert_eq!(
                lines.next().unwrap(),
                format!("SPAWNS {}", spawns.join(" ")),
                "spawns {chunk:?}"
            );
        }
    }
    assert_eq!(counts, [87, 79, 7, 144, 128, 129]);
}
