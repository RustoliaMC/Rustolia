use rustolia::maps::MapStore;
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::{self, Compound, Limits};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::storage::Compression;
use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::sync::Arc;

#[path = "crafting/components.rs"]
mod crafting;
use crafting::{bytes, components, creative, item, trace};

#[derive(Deserialize)]
struct Row {
    name: String,
    source: State,
    before: [Value; 2],
    initial: Vec<(usize, Value)>,
    preview: Value,
    creative: bool,
    quick: bool,
    after: [Value; 3],
    carried: Value,
    inventory: Vec<(usize, Value)>,
    sounds: u8,
    map: Option<State>,
}

#[derive(Deserialize)]
struct State {
    id: i32,
    x: i32,
    z: i32,
    scale: u8,
    locked: bool,
    tracking: bool,
    unlimited: bool,
    colors: Vec<(usize, u8)>,
}

impl State {
    fn check(&self, maps: &MapStore) {
        let map = maps.get(self.id).unwrap().unwrap();
        assert_eq!((map.x, map.z, map.scale), (self.x, self.z, self.scale));
        assert_eq!(map.locked, self.locked);
        assert_eq!(map.tracking, self.tracking);
        assert_eq!(map.unlimited, self.unlimited);
        let mut pixels = [0; 128 * 128];
        for &(index, color) in &self.colors {
            pixels[index] = color;
        }
        assert!(map.colors == pixels, "map {} pixels", self.id);
    }
}

fn slot(actual: Option<&Item>, row: &Value, registry: &RegistrySnapshot) {
    let Some(stack) = actual else {
        assert!(row.is_null(), "missing stack {row}");
        return;
    };
    let mut persistent = stack.clone();
    if stack.map_post_processing().is_some() {
        // Scale and lock are transient. Their bare packet includes the
        // marker while ItemStack.CODEC omits it and HashOps cannot hash it.
        let mut wire = Vec::new();
        menu::write_stack(&mut wire, registry, Some(stack)).unwrap();
        assert_eq!(wire, bytes(&row["wire"]));
        persistent.set_map_post_processing(None).unwrap();
    } else {
        components(row, stack, registry);
    }
    assert_eq!(Some(persistent), item(row));
}

fn replay(row: &Row, maps: Arc<MapStore>, registry: &RegistrySnapshot) {
    let mut menu = Menu::cartography(14, maps).unwrap();
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    let input = |value: &Value| item(value).map(|stack| creative(value, &stack, registry));
    for (i, value) in row.before.iter().enumerate() {
        inventory[i] = input(value);
        let shift = Click::new(menu.id(), 0, 30 + i as i16, 0, ContainerInput::QuickMove);
        let moved = menu
            .click(&mut inventory, &shift, row.creative, registry)
            .unwrap();
        assert!(!moved.cartography_taken && moved.dropped.is_empty());
        slot(menu.container()[i].as_ref(), value, registry);
    }
    assert!(inventory.iter().all(Option::is_none));
    for (index, value) in &row.initial {
        inventory[menu.player_index(*index).unwrap()] = input(value);
    }
    slot(menu.container()[2].as_ref(), &row.preview, registry);
    let (button, action) = if row.creative {
        (2, ContainerInput::Clone)
    } else if row.quick {
        (0, ContainerInput::QuickMove)
    } else {
        (0, ContainerInput::Pickup)
    };
    let take = Click::new(menu.id(), 0, 2, button, action);
    let result = menu
        .click(&mut inventory, &take, row.creative, registry)
        .unwrap();
    assert!(!result.ignored && result.dropped.is_empty(), "{}", row.name);
    assert_eq!(
        u8::from(result.cartography_taken),
        row.sounds,
        "{}",
        row.name
    );
    for (actual, expected) in menu.container().iter().zip(&row.after) {
        slot(actual.as_ref(), expected, registry);
    }
    slot(menu.cursor(), &row.carried, registry);
    assert_eq!(
        inventory.iter().flatten().count(),
        row.inventory.len(),
        "{}",
        row.name
    );
    for (index, value) in &row.inventory {
        slot(
            menu.slot(*index, &inventory).unwrap().as_ref(),
            value,
            registry,
        );
    }
}

fn saved(path: &Path) -> Compound {
    let bytes = Compression::Gzip
        .decode(&fs::read(path).unwrap(), 1 << 20)
        .unwrap();
    nbt::read_file(&bytes, Limits::default()).unwrap()
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
fn canvas_cartography_previews_paid_transfers_and_map_saves() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    trace(
        root,
        "parity/crafting/cartography.gradle",
        ":canvas-server:rustoliaCartographyTrace",
        "rustoliaTrace",
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    fs::write(
        root.join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )
    .unwrap();
    let java = root.join("java/data/minecraft/maps");
    let native = root.join("data/minecraft/maps");
    let (mut cases, mut paid, mut allocated) = (0, 0, 0);
    for line in fs::read_to_string(root.join("trace.jsonl"))
        .unwrap()
        .lines()
    {
        let row: Row = serde_json::from_str(line).unwrap();
        // Introduce only this source. Scales and locks must independently
        // allocate new IDs, and duplicates must keep the original ID.
        let seed = MapStore::open(root).unwrap();
        assert_eq!(seed.create(-65, 64).unwrap(), row.source.id);
        seed.save().unwrap();
        drop(seed);
        let name = format!("{}.dat", row.source.id);
        fs::copy(java.join(&name), native.join(name)).unwrap();
        let maps = Arc::new(MapStore::open(root).unwrap());
        row.source.check(&maps);
        replay(&row, maps.clone(), &registry);
        row.source.check(&maps);
        if let Some(map) = &row.map {
            map.check(&maps);
            allocated += 1;
        }
        maps.save().unwrap();
        cases += 1;
        paid += row.sounds;
    }
    assert_eq!((cases, paid, allocated), (15, 8, 8));
    assert_eq!(
        fs::read_dir(&java).unwrap().count(),
        fs::read_dir(&native).unwrap().count()
    );
    for file in fs::read_dir(java).unwrap() {
        let file = file.unwrap();
        assert!(
            saved(&file.path()) == saved(&native.join(file.file_name())),
            "map NBT mismatch {:?}",
            file.file_name()
        );
    }
}
