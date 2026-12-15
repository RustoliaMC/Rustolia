//! Compare the entire saved volume with the same supported placements on
//! Canvas terrain, including a dungeon chest in the next chunk to the east.
use super::*;
use rustolia::chunk::ChunkData;
use rustolia::chunk_wire::encode_chunk;
use rustolia::nbt::read_network;

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn generated_monster_rooms_match_canvas_after_anvil() {
    let tmp = tempfile::tempdir().unwrap();
    prepare(tmp.path(), |file| {
        matches!(
            file,
            VANILLA_SNAPSHOT
                | VANILLA_CLIMATE
                | VANILLA_TERRAIN
                | VANILLA_STRUCTURES
                | VANILLA_TEMPLES
                | VANILLA_TEMPLATES
                | VANILLA_RUINS
                | VANILLA_END_FEATURES
        )
    });
    let trace = gradle(
        "parity/terrain/monster_rooms.gradle",
        ":canvas-server:rustoliaMonsterRoomDump",
        tmp.path(),
    );
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap());
    let generator = Generator::load(registry.clone(), BiomePreset::Overworld, 0)
        .unwrap()
        .with_bastions()
        .unwrap();
    let edge = ChunkPos::new(7, -7);
    let previous = generator.generate(edge).unwrap().into_nbt();
    let generator = generator.with_monster_rooms().unwrap();
    let mut lines = trace.lines().filter_map(|s| s.strip_prefix("DUNGEON "));
    for (pos, count) in [
        (edge, 1),
        (ChunkPos::new(6, -7), 1),
        (ChunkPos::new(4, -6), 4),
    ] {
        let mut fields = lines.next().unwrap().split_ascii_whitespace();
        assert_eq!(fields.next().unwrap(), "0");
        assert_eq!(fields.next().unwrap(), pos.x.to_string());
        assert_eq!(fields.next().unwrap(), pos.z.to_string());
        let chunk = generator.generate(pos).unwrap();
        let dir = tmp.path().join(format!("room-{}-{}", pos.x, pos.z));
        std::fs::create_dir(&dir).unwrap();
        let stored = round_trip(&dir, &chunk);
        let nbt = stored.to_nbt();
        assert_eq!(nbt, chunk.into_nbt());
        let Some(Tag::Compound(structures)) = nbt.get("structures") else {
            panic!("missing structures")
        };
        for key in ["starts", "References"] {
            assert!(matches!(structures.get(key), Some(Tag::Compound(tags)) if tags.is_empty()));
        }
        assert_eq!(
            nbt.get("rustolia:terrain"),
            Some(&Tag::String("monster_rooms".into()))
        );
        compare_blocks(&registry, &stored, 0, -64, 384, fields.next().unwrap());
        let updates = unhex(fields.next_back().unwrap());
        let expected = fields
            .map(|s| read_network(&unhex(s), Default::default()).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(expected.len(), count);
        assert_eq!(stored.block_entities().unwrap(), expected);

        // Locate the entity count by comparing with the same chunk minus
        // its records. Check the complete list and the lighting boundary.
        let actual = encode_chunk(&stored, &*registry).unwrap();
        let mut empty = nbt;
        empty.remove("block_entities");
        let baseline = encode_chunk(&ChunkData::from_nbt(empty).unwrap(), &*registry).unwrap();
        let start = actual
            .iter()
            .zip(&baseline)
            .position(|(a, b)| a != b)
            .unwrap();
        assert_eq!(&actual[start..start + updates.len()], updates);
        assert_eq!(&actual[start + updates.len()..], &baseline[start + 1..]);
    }
    assert_eq!(lines.next(), None);
    let restored = generator.with_bastions().unwrap();
    assert_eq!(restored.generate(edge).unwrap().into_nbt(), previous);
}
