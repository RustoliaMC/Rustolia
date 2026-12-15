use rustolia::chunk::{BlockState, CHEST_SLOTS, ChunkData};
use rustolia::nbt::{Compound, Tag};
use rustolia::player_data::Item;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::io::ErrorKind;
use std::sync::OnceLock;

fn registry() -> &'static RegistrySnapshot {
    static VANILLA: OnceLock<RegistrySnapshot> = OnceLock::new();
    VANILLA.get_or_init(|| RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap())
}

fn fresh() -> ChunkData {
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-2, 2), -2, 1, &[], "minecraft:plains").unwrap();
    chunk
        .set_block(-17, -18, 33, BlockState::new("minecraft:chest"))
        .unwrap();
    chunk
}

fn contents() -> Vec<Option<Item>> {
    let mut slots = vec![None; CHEST_SLOTS];
    slots[0] = Some(Item::new("stone", 25).unwrap());
    let mut pick = Item::new("iron_pickaxe", 1).unwrap();
    pick.set_damage(20).unwrap();
    slots[26] = Some(pick);
    slots
}

fn stocked() -> ChunkData {
    let mut chunk = fresh();
    chunk
        .set_chest(-17, -18, 33, &contents(), registry())
        .unwrap();
    chunk
}

fn alter(change: impl FnOnce(&mut Compound)) -> ChunkData {
    let mut data = stocked().into_nbt();
    let Some(Tag::List(entries)) = data.get_mut("block_entities") else {
        panic!()
    };
    let Tag::Compound(chest) = &mut entries[0] else {
        panic!()
    };
    change(chest);
    ChunkData::from_nbt(data).unwrap()
}

fn protected(mut chunk: ChunkData) {
    let before = chunk.to_nbt();
    assert!(chunk.chest(-17, -18, 33, registry()).is_err());
    assert!(
        chunk
            .set_chest(-17, -18, 33, &vec![None; CHEST_SLOTS], registry())
            .is_err()
    );
    assert!(chunk.remove_chest(-17, -18, 33, registry()).is_err());
    assert_eq!(before, chunk.to_nbt());
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn checked_creation_edit_and_removal_on_a_single_chest() {
    let mut chunk = fresh();
    assert_eq!(
        chunk.chest(-17, -18, 33, registry()).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    let mut slots = contents();
    slots[26]
        .as_mut()
        .unwrap()
        .set_custom_name(Some("Pick 雪"))
        .unwrap();
    assert!(chunk.set_chest(-17, -18, 33, &slots, registry()).unwrap());
    assert!(!chunk.set_chest(-17, -18, 33, &slots, registry()).unwrap());
    let mut loaded = ChunkData::from_nbt(chunk.into_nbt()).unwrap();
    assert_eq!(loaded.chest(-17, -18, 33, registry()).unwrap(), slots);
    slots.swap(0, 26);
    assert!(loaded.set_chest(-17, -18, 33, &slots, registry()).unwrap());
    assert_eq!(
        loaded.remove_chest(-17, -18, 33, registry()).unwrap(),
        slots
    );
    assert!(loaded.block_entities().unwrap().is_empty());
    assert!(loaded.set_chest(-16, -18, 33, &slots, registry()).is_err());
    assert!(loaded.set_chest(-17, -18, 34, &slots, registry()).is_err());
    assert!(
        loaded
            .set_chest(-17, -18, 33, &slots[..26], registry())
            .is_err()
    );
    for kind in ["left", "right"] {
        loaded
            .set_block(
                -17,
                -18,
                33,
                BlockState::new("minecraft:chest").with_property("type", kind),
            )
            .unwrap();
        assert!(loaded.set_chest(-17, -18, 33, &slots, registry()).is_err());
    }
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn custom_chest_fields_survive_edits_and_prevent_destructive_removal() {
    let mut data = alter(|chest| {
        chest.insert("PublicBukkitValues", Tag::ByteArray(vec![1, 2, 3]));
    })
    .into_nbt();
    let other = Tag::Compound(
        [
            ("x", Tag::Int(-18)),
            ("y", Tag::Int(-18)),
            ("z", Tag::Int(33)),
            ("id", Tag::String("plugin:foo".into())),
        ]
        .into_iter()
        .collect(),
    );
    let Some(Tag::List(entries)) = data.get_mut("block_entities") else {
        panic!()
    };
    entries.insert(0, other.clone());
    let mut chunk = ChunkData::from_nbt(data).unwrap();
    let mut slots = contents();
    slots[20] = Some(Item::new("stone", 64).unwrap());
    chunk.set_chest(-17, -18, 33, &slots, registry()).unwrap();
    assert!(chunk.remove_chest(-17, -18, 33, registry()).is_err());
    let entries = chunk.block_entities().unwrap();
    assert_eq!(entries[0], other);
    let Tag::Compound(fields) = &entries[1] else {
        panic!()
    };
    assert_eq!(
        fields.get("PublicBukkitValues"),
        Some(&Tag::ByteArray(vec![1, 2, 3]))
    );
    assert_eq!(chunk.chest(-17, -18, 33, registry()).unwrap(), slots);
}

#[test]
#[ignore = "requires a current vanilla registry snapshot"]
fn loot_tables_locks_unsupported_components_and_ambiguous_entities_are_protected() {
    for key in [
        "LootTable",
        "LootTableSeed",
        "Paper.LootableData",
        "lock",
        "Lock",
        "keepPacked",
        "components",
        "Items",
        "id",
    ] {
        protected(alter(|chest| {
            chest.insert(key, Tag::Byte(1));
        }));
    }
    let mut data = stocked().into_nbt();
    let Some(Tag::List(entries)) = data.get_mut("block_entities") else {
        panic!()
    };
    entries.push(entries[0].clone());
    protected(ChunkData::from_nbt(data).unwrap());
    for (key, value) in [
        ("Slot", Tag::Byte(26)),
        ("Slot", Tag::Byte(-1)),
        ("count", Tag::Int(65)),
        ("count", Tag::Int(0)),
        ("id", Tag::String("minecraft:missing".into())),
        ("custom", Tag::Long(0)),
        (
            "components",
            Tag::Compound(
                [(
                    "minecraft:custom_name",
                    Tag::Compound(
                        [("text", Tag::String("keep".into())), ("bold", Tag::Byte(1))]
                            .into_iter()
                            .collect(),
                    ),
                )]
                .into_iter()
                .collect(),
            ),
        ),
    ] {
        protected(alter(|chest| {
            let Some(Tag::List(items)) = chest.get_mut("Items") else {
                panic!()
            };
            let Tag::Compound(stack) = &mut items[0] else {
                panic!()
            };
            stack.insert(key, value);
        }));
    }
    let mut chunk = stocked();
    let mut slots = contents();
    slots[26] = Some(Item::new("iron_pickaxe", 2).unwrap());
    assert!(chunk.set_chest(-17, -18, 33, &slots, registry()).is_err());
    assert_eq!(chunk.chest(-17, -18, 33, registry()).unwrap(), contents());
}
