use rustolia::crafting::RecipeUnlocks;
use rustolia::registry::RegistrySnapshot;
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

#[derive(Deserialize)]
struct Trace {
    items: HashMap<String, BTreeSet<String>>,
    slots: Vec<Vec<String>>,
    tick: Vec<String>,
    water: Vec<String>,
}

pub(super) fn check(
    root: &Path,
    registry: &RegistrySnapshot,
    unlocks: &RecipeUnlocks,
    count: usize,
) {
    let mut trace: Trace =
        serde_json::from_slice(&std::fs::read(root.join("unlocks.json")).unwrap()).unwrap();
    assert_eq!(unlocks.recipe_count(), count);
    assert_eq!(trace.tick, unlocks.tick());
    assert_eq!(trace.water, unlocks.water());
    assert_eq!(trace.slots.len(), 42);
    for (occupied, names) in trace.slots.into_iter().enumerate() {
        assert_eq!(names, unlocks.inventory(None, occupied).collect::<Vec<_>>());
    }
    for item in registry.entries("minecraft:item").unwrap() {
        let found: BTreeSet<_> = unlocks
            .inventory(Some(item), 1)
            .map(str::to_owned)
            .collect();
        assert_eq!(
            trace.items.remove(item).unwrap_or_default(),
            found,
            "{item}"
        );
    }
    assert!(trace.items.is_empty());
}
