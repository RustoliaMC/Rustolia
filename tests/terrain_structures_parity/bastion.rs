use super::*;
use rustolia::terrain::BaseBlock;
use std::collections::BTreeMap;

pub(super) fn compare(registry: &RegistrySnapshot, climate: &Climate, terrain: &Terrain) {
    let trace = generate(
        "parity/terrain/bastions.gradle",
        ":canvas-server:rustoliaBastionDump",
    );
    let mut bytes = std::fs::read(VANILLA_BASTIONS).unwrap();
    let bastions = BastionCatalog::from_bytes(&bytes, registry).unwrap();
    bytes[31] ^= 1;
    assert!(BastionCatalog::from_bytes(&bytes, registry).is_err());
    bytes[31] ^= 1;
    let offset = bytes.windows(7).position(|s| s == b"ALIGNED").unwrap();
    bytes[offset] = b'X';
    let mut crc = Crc::new();
    let (data, tail) = bytes.split_last_chunk_mut::<4>().unwrap();
    crc.update(data);
    *tail = crc.sum().to_be_bytes();
    assert!(BastionCatalog::from_bytes(&bytes, registry).is_err());
    let catalog = StructureCatalog::load(VANILLA_STRUCTURES, registry)
        .unwrap()
        .with_bastions(bastions)
        .with_fortresses(FortressCatalog::load(VANILLA_FORTRESSES, registry).unwrap());
    let states = [
        BaseBlock::Air,
        BaseBlock::Stone,
        BaseBlock::Netherrack,
        BaseBlock::Water,
        BaseBlock::Lava,
        BaseBlock::EndStone,
    ]
    .map(|b| registry.default_block_state(b.name()).unwrap());
    let mut results = [0; 9];
    let mut samples = BTreeMap::new();
    let mut lines = trace
        .lines()
        .filter(|s| {
            ["BASTION ", "SLICE ", "ENTITIES ", "SPAWNS "]
                .iter()
                .any(|p| s.starts_with(p))
        })
        .peekable();
    while let Some(line) = lines.next() {
        let f = line.split_ascii_whitespace().collect::<Vec<_>>();
        assert_eq!(f[0], "BASTION");
        let seed = f[1].parse::<i64>().unwrap();
        let pos = ChunkPos::new(f[2].parse().unwrap(), f[3].parse().unwrap());
        let (plan, sampler) = samples.entry(seed).or_insert_with(|| {
            (
                catalog.plan(climate, BiomePreset::Nether, seed),
                terrain.sampler(BiomePreset::Nether, seed),
            )
        });
        let start = plan.bastion_start(sampler, pos).unwrap();
        assert_ne!(
            start.is_some(),
            plan.fortress_start(sampler, pos).unwrap().is_some()
        );
        results[0] += 1;
        if f[4] == "-" {
            assert!(start.is_none());
            continue;
        }
        let start = start.unwrap();
        let nbt = start.to_nbt();
        let Some(Tag::List(children)) = nbt.get("Children") else {
            panic!("missing pieces")
        };
        results[1] += 1;
        results[2] += children.len();
        let actual = hex(nbt);
        if actual != f[4] {
            let i = actual
                .bytes()
                .zip(f[4].bytes())
                .take_while(|(a, b)| a == b)
                .count();
            panic!(
                "layout {seed} {pos:?} diverges at nibble {i} {:?} {:?}",
                &actual[i.saturating_sub(12)..(i + 56).min(actual.len())],
                &f[4][i.saturating_sub(12)..(i + 56).min(f[4].len())]
            );
        }
        if !lines.peek().is_some_and(|l| l.starts_with("SLICE ")) {
            continue;
        }
        let [nw, se] = start.chunk_bounds();
        for z in nw.z..=se.z {
            for x in nw.x..=se.x {
                let chunk = ChunkPos::new(x, z);
                let slice = start.place_chunk(registry, chunk).unwrap();
                let mut cells = vec![states[0]; 256 * 256];
                for (i, c) in sampler.base_chunk(x, z).iter().enumerate() {
                    cells[(i / 128) * 256 + i % 128] = states[c.block as usize];
                }
                for ([x, y, z], id) in slice.blocks {
                    assert_eq!(ChunkPos::new(x >> 4, z >> 4), chunk);
                    cells[(((z & 15) * 16 + (x & 15)) * 256 + y) as usize] = id;
                }
                let row = lines.next().unwrap();
                let prefix = format!("SLICE {x} {z} {} ", slice.random_draws);
                let data = row
                    .strip_prefix(&prefix)
                    .unwrap_or_else(|| panic!("missing {prefix}"));
                compare_nether_chunk(chunk, &cells, data);
                results[3] += 1;
                results[4] += slice.random_draws as usize;
                let entities = slice
                    .block_entities
                    .into_iter()
                    .map(|e| {
                        match e.block.as_str() {
                            "minecraft:chest" => results[5] += 1,
                            "minecraft:spawner" => results[6] += 1,
                            _ => panic!("unexpected bastion container"),
                        }
                        hex(e.data)
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                assert_eq!(
                    lines.next().unwrap(),
                    format!("ENTITIES {entities}"),
                    "{chunk:?}"
                );
                results[7] += slice.pending_spawns.len();
                // NBT compound key ordering changes during Java's copy of the entity.
                let expected = lines
                    .next()
                    .unwrap()
                    .strip_prefix("SPAWNS ")
                    .unwrap()
                    .split_ascii_whitespace()
                    .map(|s| {
                        let bytes = (0..s.len())
                            .step_by(2)
                            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
                            .collect::<Vec<_>>();
                        rustolia::nbt::read_network(&bytes, Default::default()).unwrap()
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    slice
                        .pending_spawns
                        .into_iter()
                        .map(Tag::Compound)
                        .collect::<Vec<_>>(),
                    expected,
                    "{chunk:?}"
                );
                if pos == chunk {
                    assert_eq!(hex(slice.start), actual);
                    results[8] += 1;
                }
            }
        }
    }
    assert_eq!(results, [63, 50, 5366, 81, 392, 34, 1, 140, 4]);
    drop(samples);
    fortress::compare_overlaps(
        registry,
        climate,
        terrain,
        catalog,
        states,
        &trace,
        StructureProfile::Bastions,
    );
}
