//! Trial chamber owner from the 26.3 stock structure capture, seed 12345.
//! The reward template has no rotation and places its vault at local (1,1,1).
//! Use RUSTOLIA_DATA_DIR for the template snapshots and CRABGEN_DATA_263 for reports.
//! CRABGEN_TRIAL_CAPTURE_263 optionally names a new output directory.
//! CRABGEN_STRUCTURES_263 optionally points to the stock trial.structures.nbt directory.

use super::{Arrival, Compound, SEED, Tag, io, player_round_trip, wire_state};
use rustolia::{
    chunk::ChunkData,
    nbt::{Limits, read_file},
};
use std::{env, fs, path::PathBuf};

const CHAMBERS: &str = "minecraft:trial_chambers";
const VAULT: [i32; 3] = [16361, -23, 16475];

#[test]
#[ignore = "requires local 26.3 structure snapshots and CrabGen reports"]
fn frozen_trial_chamber_reaches_player_and_survives_restart() -> io::Result<()> {
    let output = env::var_os("CRABGEN_TRIAL_CAPTURE_263").map(PathBuf::from);
    player_round_trip(Arrival::Trial, output.as_deref())
}

pub(super) fn check_packet(data: &[u8]) {
    // The trial capture's blocks.tsv assigns this protocol-777 state ID to
    // vault[facing=north,ominous=true,vault_state=inactive].
    assert_eq!(wire_state(data, VAULT), 35519);
}

fn compound<'a>(data: &'a Compound, key: &str) -> &'a Compound {
    let Some(Tag::Compound(value)) = data.get(key) else {
        panic!("missing {key}");
    };
    value
}

fn is_at(data: &Compound, [x, y, z]: [i32; 3]) -> bool {
    data.get("x") == Some(&Tag::Int(x))
        && data.get("y") == Some(&Tag::Int(y))
        && data.get("z") == Some(&Tag::Int(z))
}

fn check_vault(chunk: &ChunkData) {
    let [x, y, z] = VAULT;
    let block = chunk.block(x, y, z).unwrap();
    assert_eq!(*block.name(), "minecraft:vault");
    for (key, value) in [
        ("facing", "north"),
        ("ominous", "true"),
        ("vault_state", "inactive"),
    ] {
        assert_eq!(*block.property(key).unwrap(), value, "{key}");
    }
    let mut entities = chunk
        .block_entities()
        .unwrap()
        .iter()
        .filter_map(|tag| match tag {
            Tag::Compound(record) if is_at(record, VAULT) => Some(record),
            _ => None,
        });
    let entity = entities.next().expect("trial vault block entity");
    assert!(entities.next().is_none());
    assert_eq!(
        entity.get("id"),
        Some(&Tag::String("minecraft:vault".into()))
    );
    assert_eq!(entity.get("keepPacked"), Some(&Tag::Byte(0)));
    let config = compound(entity, "config");
    assert_eq!(
        compound(config, "key_item").get("id"),
        Some(&Tag::String("minecraft:ominous_trial_key".into()))
    );
    assert_eq!(
        config.get("loot_table"),
        Some(&Tag::String(
            "minecraft:chests/trial_chambers/reward_ominous".into()
        ))
    );
}

// Optional comparison of the full owner record. The capture stops before
// placement. This jigsaw start should not acquire mutable placement flags.
fn compare_stock(actual: &Compound) {
    let Some(dir) = env::var_os("CRABGEN_STRUCTURES_263") else {
        return;
    };
    let path = PathBuf::from(dir).join("trial.structures.nbt");
    let limits = Limits::uncompressed();
    assert!(path.metadata().unwrap().len() <= limits.max_bytes);
    let stock = read_file(&fs::read(path).unwrap(), limits).unwrap();
    assert_eq!(stock.get("seed"), Some(&Tag::Long(SEED)));
    assert_eq!(stock.get("DataVersion"), Some(&Tag::Int(5023)));
    let Some(Tag::List(owners)) = stock.get("owners") else {
        panic!("missing owners")
    };
    let pos = Arrival::Trial.center();
    let saved = owners
        .iter()
        .find_map(|tag| match tag {
            Tag::Compound(owner)
                if owner.get("x") == Some(&Tag::Int(pos.x))
                    && owner.get("z") == Some(&Tag::Int(pos.z)) =>
            {
                Some(compound(owner, "structures"))
            }
            _ => None,
        })
        .expect("stock trial owner");
    assert!(
        actual == saved,
        "trial starts or references differ from 26.3"
    );
}

pub(super) fn verify(chunk: &ChunkData) {
    let pos = Arrival::Trial.center();
    assert_eq!(chunk.pos(), pos);
    check_vault(chunk);
    let fields = chunk.to_nbt();
    assert_eq!(
        fields.get("rustolia:terrain"),
        Some(&Tag::String("trial_chambers".into()))
    );
    let structures = compound(&fields, "structures");
    assert_eq!(
        compound(structures, "References").get(CHAMBERS),
        Some(&Tag::LongArray(vec![pos.packed()]))
    );
    let start = compound(compound(structures, "starts"), CHAMBERS);
    assert_eq!(start.get("id"), Some(&Tag::String(CHAMBERS.into())));
    assert_eq!(start.get("ChunkX"), Some(&Tag::Int(pos.x)));
    assert_eq!(start.get("ChunkZ"), Some(&Tag::Int(pos.z)));
    let Some(Tag::List(children)) = start.get("Children") else {
        panic!("missing trial pieces")
    };
    assert_eq!(children.len(), 256);
    for (i, name, bounds) in [
        (0, "corridor/end_1", [16352, -37, 16464, 16370, -18, 16482]),
        (
            1,
            "reward/ominous_vault",
            [16360, -24, 16474, 16362, -21, 16476],
        ),
    ] {
        let Tag::Compound(piece) = &children[i] else {
            panic!("invalid trial piece")
        };
        assert_eq!(piece.get("BB"), Some(&Tag::IntArray(bounds.to_vec())));
        assert_eq!(
            compound(piece, "pool_element").get("location"),
            Some(&Tag::String(format!("{CHAMBERS}/{name}").into()))
        );
    }
    compare_stock(structures);
}
