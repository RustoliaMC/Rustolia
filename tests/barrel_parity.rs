use rustolia::chunk::{BlockState, ChunkData, StorageGrid};
use rustolia::nbt::{self, Compound, Limits, Tag};
use rustolia::player_data::Item;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::process::Command;

const POS: [i32; 3] = [-17, 65, 33];

fn chunk_with(kind: &str) -> ChunkData {
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-2, 2), 4, 1, &[], "minecraft:plains").unwrap();
    chunk.set_block(-17, 65, 33, BlockState::new(kind)).unwrap();
    chunk
}

fn replace_entity(chunk: ChunkData, entity: Compound) -> ChunkData {
    let mut raw = chunk.into_nbt();
    raw.insert("block_entities", Tag::List(vec![Tag::Compound(entity)]));
    ChunkData::from_nbt(raw).unwrap()
}

fn entity(chunk: &ChunkData) -> &Compound {
    let [Tag::Compound(tag)] = chunk.block_entities().unwrap() else {
        panic!()
    };
    tag
}

#[test]
fn ender_chest_never_contains_the_players_inventory() {
    let mut chunk = chunk_with("minecraft:ender_chest");
    assert!(chunk.set_ender_chest(-17, 65, 33).unwrap());
    assert!(!chunk.set_ender_chest(-17, 65, 33).unwrap());
    let mut tag = chunk.ender_chest(-17, 65, 33).unwrap().clone();
    assert!(tag.get("Items").is_none());
    chunk.remove_ender_chest(-17, 65, 33).unwrap();
    assert!(chunk.block_entities().unwrap().is_empty());
    tag.insert("CustomName", Tag::String("Bank".into()));
    let mut chunk = replace_entity(chunk, tag.clone());
    assert!(chunk.remove_ender_chest(-17, 65, 33).is_err());
    assert_eq!(entity(&chunk), &tag);
}

#[test]
#[ignore = "requires a vanilla registry snapshot"]
fn changing_barrel_capacity_cannot_truncate_contents_or_replace_custom_data() {
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    assert!(StorageGrid::barrel(0).is_err() && StorageGrid::barrel(7).is_err());
    let grid = StorageGrid::barrel(6).unwrap();
    let small = StorageGrid::barrel(3).unwrap();
    let mut chunk = chunk_with("minecraft:barrel");
    let mut slots = vec![None; 54];
    slots[53] = Some(Item::new("stone", 64).unwrap());
    assert!(grid.write(&mut chunk, POS, &slots, &registry).unwrap());
    assert!(!grid.write(&mut chunk, POS, &slots, &registry).unwrap());
    let saved = entity(&chunk).clone();
    assert!(small.read(&chunk, POS, &registry).is_err());
    assert!(
        small
            .write(&mut chunk, POS, &slots[..27], &registry)
            .is_err()
    );
    assert!(small.remove(&mut chunk, POS, &registry).is_err());
    assert!(
        grid.write(&mut chunk, POS, &slots[..27], &registry)
            .is_err()
    );
    slots[53].as_mut().unwrap().count = 65;
    assert!(grid.write(&mut chunk, POS, &slots, &registry).is_err());
    assert_eq!(entity(&chunk), &saved);
    let Some(Tag::List(items)) = saved.get("Items") else {
        panic!()
    };
    for (key, value) in [
        ("id", Tag::String("minecraft:chest".into())),
        ("keepPacked", Tag::Byte(1)),
        ("Items", Tag::List(vec![items[0].clone(); 2])),
        (
            "LootTable",
            Tag::String("minecraft:chests/simple_dungeon".into()),
        ),
    ] {
        let mut bad = saved.clone();
        bad.insert(key, value);
        chunk = replace_entity(chunk, bad.clone());
        assert!(
            grid.write(&mut chunk, POS, &vec![None; 54], &registry)
                .is_err()
        );
        assert!(grid.remove(&mut chunk, POS, &registry).is_err());
        assert_eq!(entity(&chunk), &bad);
    }
    let mut custom = saved;
    custom.insert("plugin_data", Tag::Long(123));
    chunk = replace_entity(chunk, custom);
    grid.write(&mut chunk, POS, &vec![None; 54], &registry)
        .unwrap();
    assert!(grid.remove(&mut chunk, POS, &registry).is_err());
    assert_eq!(entity(&chunk).get("plugin_data"), Some(&Tag::Long(123)));
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_configured_barrels_placement_and_ender_chest_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let mut cases = Vec::new();
    for rows in 1..=6 {
        let grid = StorageGrid::barrel(rows).unwrap();
        let mut chunk = chunk_with("minecraft:barrel");
        let mut slots = vec![None; grid.capacity()];
        slots[0] = Some(Item::new("stone", 42).unwrap());
        let mut tool = Item::new("diamond_pickaxe", 1).unwrap();
        tool.set_damage(131).unwrap();
        slots[grid.capacity() - 1] = Some(tool);
        grid.write(&mut chunk, POS, &slots, &registry).unwrap();
        fs::write(
            root.join(format!("rust-{rows}.nbt")),
            nbt::write_file(entity(&chunk)).unwrap(),
        )
        .unwrap();
        cases.push((grid, chunk, slots));
    }
    let mut ender = chunk_with("minecraft:ender_chest");
    ender.set_ender_chest(-17, 65, 33).unwrap();
    fs::write(
        root.join("rust-ender.nbt"),
        nbt::write_file(entity(&ender)).unwrap(),
    )
    .unwrap();
    let status = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/barrels/trace.gradle",
        ":canvas-server:rustoliaBarrelTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", root.display()))
    .status()
    .unwrap();
    assert!(status.success());
    let java = |name: &str| {
        nbt::read_file(
            &fs::read(root.join(format!("java-{name}.nbt"))).unwrap(),
            Limits::default(),
        )
        .unwrap()
    };
    assert_eq!(entity(&ender), &java("ender"));
    for (grid, mut chunk, mut slots) in cases {
        slots[0] = None;
        slots[1] = Some(Item::new("dirt", 17).unwrap());
        grid.write(&mut chunk, POS, &slots, &registry).unwrap();
        let tag = java(&grid.rows().to_string());
        assert_eq!(entity(&chunk), &tag);
        let mut loaded = replace_entity(chunk, tag);
        assert_eq!(grid.read(&loaded, POS, &registry).unwrap(), slots);
        assert_eq!(grid.remove(&mut loaded, POS, &registry).unwrap(), slots);
        assert!(loaded.block_entities().unwrap().is_empty());
    }
    let records = fs::read_to_string(root.join("directions")).unwrap();
    assert_eq!(records.lines().count(), 1455);
    for line in records.lines() {
        let mut fields = line.split_ascii_whitespace();
        let angles = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
        assert_eq!(
            rustolia::physics::barrel_facing(angles),
            fields.next().unwrap(),
            "{angles:?}"
        );
    }
}
