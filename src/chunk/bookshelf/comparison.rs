//! SelectableSlotContainer hit tests, shelf mutations, and single
//! HopperBlockEntity.pushItemsTick transfers with no plugin listeners.
use super::Shelf;
use crate::chunk::Hopper;
use crate::chunk_wire::ChunkIds;
use crate::hopper::{self, Endpoint};
use crate::nbt::{self, Compound, Limits};
use crate::player_data::Item;
use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde::Deserialize;
use std::path::Path;
use std::process::Command;
use std::{fs, io};

const POS: [i32; 3] = [-17, 64, 31];

fn saved(root: &Path, key: &str) -> io::Result<Compound> {
    let data = fs::read(root.join(format!("{key}.nbt")))?;
    Ok(nbt::read_file(&data, Limits::default()).unwrap())
}

#[derive(Deserialize, Debug)]
struct Hit {
    facing: String,
    face: usize,
    hit: [f32; 3],
    slot: i32,
}

#[derive(Deserialize, Debug)]
struct Action {
    slot: usize,
    item: Option<String>,
    accepts: bool,
    place: bool,
    updated: bool,
    state: u32,
    signal: u8,
}

fn interactions(root: &Path, registry: &RegistrySnapshot) -> io::Result<()> {
    let hits = fs::read_to_string(root.join("hits.jsonl"))?;
    assert_eq!(hits.lines().count(), 200);
    for line in hits.lines() {
        let row: Hit = serde_json::from_str(line)?;
        assert_eq!(
            Shelf::hit_slot(&row.facing, row.face, row.hit.map(f64::from)),
            usize::try_from(row.slot).ok(),
            "{row:?}"
        );
    }
    let actions = fs::read_to_string(root.join("actions.jsonl"))?;
    assert_eq!(actions.lines().count(), 17);
    let mut shelf = Shelf::default();
    for (index, line) in actions.lines().enumerate() {
        let row: Action = serde_json::from_str(line)?;
        let item = row.item.as_deref().map(|id| Item::new(id, 1)).transpose()?;
        assert_eq!(
            item.as_ref().is_some_and(|i| Shelf::accepts(i, registry)),
            row.accepts,
            "{row:?}"
        );
        assert_eq!(
            item.as_ref()
                .is_some_and(|i| shelf.can_place(row.slot, i, registry)),
            row.place,
            "{row:?}"
        );
        assert_eq!(
            shelf.set_item(row.slot, item, registry)?,
            row.updated,
            "{row:?}"
        );
        assert_eq!(
            registry.block_id(&shelf.state("east")),
            Some(row.state),
            "{row:?}"
        );
        assert_eq!(shelf.comparator_output(), row.signal, "{row:?}");
        let tag = saved(root, &format!("action{index}"))?;
        assert_eq!(shelf.to_nbt(POS, registry)?, tag, "{row:?}");
        let loaded = Shelf::from_nbt(&tag, registry)?;
        assert_eq!(loaded, shelf, "{row:?}");
        shelf = loaded;
    }
    Ok(())
}

#[derive(Deserialize, Debug)]
struct Flow {
    name: String,
    pull: bool,
    facing: u8,
    updated: bool,
    state: u32,
    signal: u8,
}

fn transfers(root: &Path, registry: &RegistrySnapshot) -> io::Result<()> {
    let flows = fs::read_to_string(root.join("flows.jsonl"))?;
    assert_eq!(flows.lines().count(), 13);
    for line in flows.lines() {
        let row: Flow = serde_json::from_str(line)?;
        let load = |suffix: &str| saved(root, &format!("{}-{suffix}", row.name));
        let mut shelf = Shelf::from_nbt(&load("in")?, registry)?;
        let mut hopper = Hopper::from_nbt(&load("hopper-in")?, registry)?;
        let mut state = shelf.state("east");
        let mut updated = false;
        let side = Endpoint::Shelf(&mut shelf, &mut updated);
        let (dest, source) = if row.pull {
            (None, Some(side))
        } else {
            (Some(side), None)
        };
        hopper::tick(&mut hopper, true, row.facing, dest, source, registry)?;
        assert_eq!(updated, row.updated, "{row:?}");
        // A merge can shrink the shelf's source stack in place. Java then
        // sees an empty slot during removal, retaining the old visual flags
        // and comparator output even though the saved contents changed.
        if updated {
            state = shelf.state("east");
        }
        assert_eq!(registry.block_id(&state), Some(row.state), "{row:?}");
        assert_eq!(shelf.comparator_output(), row.signal, "{row:?}");
        assert_eq!(shelf.to_nbt(POS, registry)?, load("out")?, "{row:?}");
        assert_eq!(
            hopper,
            Hopper::from_nbt(&load("hopper-out")?, registry)?,
            "{row:?}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry, JDK 25 and assembled Canvas classes"]
fn chiseled_bookshelf_hits_storage_hoppers_and_comparator_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = Command::new(gradle)
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/bookshelf/trace.gradle",
            ":canvas-server:rustoliaShelfTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", dir.path().display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    interactions(dir.path(), &registry)?;
    transfers(dir.path(), &registry)
}
