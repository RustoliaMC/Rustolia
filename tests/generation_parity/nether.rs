//! Real biome filling, structure references, terrain and biome decoration
//! from the pinned generator. Compare the saved Anvil result for each target.
use super::*;
use rustolia::nbt::{Compound, read_network};
use std::collections::{BTreeSet, HashMap};

fn tags<'a>(data: &'a Compound, key: &str) -> &'a [Tag] {
    let Some(Tag::List(values)) = data.get(key) else {
        panic!("expected {key} list")
    };
    values
}

pub(super) fn compare_population(registry: Arc<RegistrySnapshot>, root: &Path) {
    let trace = gradle(
        "parity/terrain/nether_population.gradle",
        ":canvas-server:rustoliaNetherPopulation",
        root,
    );
    let names = trace
        .lines()
        .find_map(|l| l.strip_prefix("FEATURES "))
        .unwrap()
        .split_ascii_whitespace()
        .collect::<BTreeSet<_>>();
    let raw = std::fs::read(VANILLA_END_FEATURES).unwrap();
    let snapshot: serde_json::Value = serde_json::from_slice(&raw[16..raw.len() - 4]).unwrap();
    let expected = snapshot["minecraft:nether"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(names, expected);
    assert_eq!(names.len(), 37);
    let mut generators = HashMap::new();
    let mut targets = BTreeSet::new();
    let mut refs = [0; 3];
    let mut totals = [0; 4];
    for line in trace.lines().filter(|l| l.starts_with("POPULATION ")) {
        let f = line.split_ascii_whitespace().collect::<Vec<_>>();
        let seed = f[1].parse::<i64>().unwrap();
        let pos = ChunkPos::new(f[2].parse().unwrap(), f[3].parse().unwrap());
        assert!(targets.insert((seed, pos)));
        let generator = generators.entry(seed).or_insert_with(|| {
            Generator::load(registry.clone(), BiomePreset::Nether, seed)
                .unwrap()
                .with_bastions()
                .unwrap()
        });
        let dir = root.join(format!("nether-{seed}-{}-{}", pos.x, pos.z));
        std::fs::create_dir(&dir).unwrap();
        let chunk = generator.generate(pos).unwrap();
        let stored = round_trip(&dir, &chunk);
        assert_eq!(stored.to_nbt(), chunk.into_nbt());
        compare_blocks(&registry, &stored, seed, 0, 256, f[4]);
        let Tag::Compound(expected) = read_network(&unhex(f[5]), Default::default()).unwrap()
        else {
            panic!("missing Nether metadata")
        };
        let nbt = stored.to_nbt();
        let Some(Tag::Compound(structures)) = nbt.get("structures") else {
            panic!("missing structures")
        };
        assert_eq!(
            structures.get("References"),
            expected.get("refs"),
            "{seed} {pos:?}"
        );
        let Some(Tag::Compound(keys)) = structures.get("References") else {
            panic!("missing references")
        };
        for (n, k) in refs.iter_mut().zip([
            "minecraft:bastion_remnant",
            "minecraft:fortress",
            "minecraft:nether_fossil",
        ]) {
            if let Some(Tag::LongArray(ids)) = keys.get(k) {
                *n += ids.len();
            }
        }
        for key in [
            "block_ticks",
            "fluid_ticks",
            "block_entities",
            "PostProcessing",
        ] {
            assert_eq!(nbt.get(key), expected.get(key), "{key} {seed} {pos:?}");
        }
        let empty = Tag::List(vec![]);
        assert_eq!(
            nbt.get("rustolia:pending_structure_spawns")
                .unwrap_or(&empty),
            expected.get("spawns").unwrap(),
            "spawns {seed} {pos:?}"
        );
        totals[0] += tags(&expected, "fluid_ticks").len();
        totals[1] += tags(&expected, "spawns").len();
        totals[2] += tags(&expected, "block_entities").len();
        for section in tags(&expected, "PostProcessing") {
            let Tag::List(offsets) = section else {
                panic!("missing post-processing section")
            };
            totals[3] += offsets.len();
        }
    }
    assert_eq!(generators.len(), 3);
    assert_eq!(targets.len(), 35);
    assert_eq!(refs, [21, 21, 21]);
    assert_eq!(totals, [142, 88, 26, 581]);
}
