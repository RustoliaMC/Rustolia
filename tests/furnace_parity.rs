use rustolia::furnace::{Furnace, FurnaceKind, Furnaces, VANILLA_FURNACES};
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::{self, Limits};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::process::Command;
use std::sync::Arc;
#[path = "crafting/unlocks.rs"]
mod unlocks;

const KINDS: [FurnaceKind; 3] = [
    FurnaceKind::Furnace,
    FurnaceKind::BlastFurnace,
    FurnaceKind::Smoker,
];
const SCRIPT: &str = r#"set 3 raw_iron 12
set 4 beef 7
set 5 coal 4
set 6 oak_log 4
set 7 dirt 4
set 8 bucket 11
set 2 iron_ingot 12
click 5 0 QUICK_MOVE
click 3 0 QUICK_MOVE
click 4 0 QUICK_MOVE
click 7 0 QUICK_MOVE
click 2 1 PICKUP
click 2 0 PICKUP
click 2 1 PICKUP
click 10 0 PICKUP
click 0 0 QUICK_MOVE
click 6 0 QUICK_MOVE
click 1 0 QUICK_MOVE
click 8 0 PICKUP
click 1 0 PICKUP
click 8 0 PICKUP
click 2 1 PICKUP
click 1 0 QUICK_MOVE
click 0 0 QUICK_MOVE
set 2 iron_ingot 32
click 2 0 QUICK_MOVE
set 2 iron_ingot 33
set 30 iron_ingot 51
click 30 0 PICKUP
click 2 0 PICKUP
click 30 0 PICKUP
click 2 0 QUICK_MOVE
set 30 coal 20
click 1 0 SWAP
click 1 0 SWAP
set 30 dirt 20
click 1 0 SWAP
click 2 0 SWAP
set 2 iron_ingot 20
click 2 0 THROW
click 2 1 THROW
"#;

fn item(name: &str, n: u8) -> Option<Item> {
    Some(Item::new(name, n).unwrap())
}

fn read<const N: usize>(data: &mut &[u8]) -> [u8; N] {
    let (value, rest) = data.split_at(N);
    *data = rest;
    value.try_into().unwrap()
}

fn packet(data: &mut &[u8], id: u32, body: &[u8], description: &str) {
    let size = u32::from_be_bytes(read(data)) as usize;
    let (packet, tail) = data.split_at(size);
    *data = tail;
    assert_eq!(u32::from(packet[0]), id);
    assert_eq!(&packet[1..], body, "{description}");
}

fn displays(tables: &Furnaces, mut data: &[u8]) {
    use rustolia::crafting::{PLACE_GHOST_RECIPE, RECIPE_BOOK_ADD, book_add};
    let count = u32::from_be_bytes(read(&mut data)) as usize;
    assert_eq!(count, 107);
    assert_eq!(count, tables.displays().len());
    let mut entries = Vec::new();
    for entry in tables.displays() {
        assert_eq!(tables.display(entry.id).unwrap().recipe, entry.recipe);
        assert_eq!(tables.displays_for(&entry.recipe)[0].id, entry.id);
        packet(
            &mut data,
            RECIPE_BOOK_ADD,
            &book_add(&[(entry, true)], false),
            &entry.recipe,
        );
        packet(
            &mut data,
            PLACE_GHOST_RECIPE,
            &entry.ghost(14),
            &entry.recipe,
        );
        entries.push((entry, true));
    }
    for replace in [false, true] {
        packet(
            &mut data,
            RECIPE_BOOK_ADD,
            &book_add(&entries, replace),
            "cookbook",
        );
    }
    assert!(data.is_empty());
}

fn awards(tables: &Furnaces, furnace: &mut Furnace, data: &mut &[u8]) {
    let mut random = rustolia::random::LegacyRandomSource::new(777);
    let paid = furnace.take_result_awards(tables, &mut random);
    let mut keys = Vec::new();
    for _ in 0..u32::from_be_bytes(read(data)) {
        let len = u16::from_be_bytes(read(data)) as usize;
        let (key, rest) = data.split_at(len);
        *data = rest;
        keys.push(std::str::from_utf8(key).unwrap());
    }
    let points: Vec<_> = (0..u32::from_be_bytes(read(data)))
        .map(|_| i32::from_be_bytes(read(data)))
        .collect();
    assert_eq!(paid.recipes, keys);
    assert_eq!(paid.points, points);
    assert!(furnace.recipes_used().is_empty());
    assert_eq!(
        furnace.take_result_awards(tables, &mut random),
        Default::default()
    );
}

fn placement(registry: &RegistrySnapshot, tables: &Arc<Furnaces>, mut data: &[u8]) {
    use nbt::Tag;
    for kind in KINDS {
        let (raw, cooked) = if kind == FurnaceKind::Smoker {
            ("beef", "cooked_beef")
        } else {
            ("raw_gold", "gold_ingot")
        };
        let mut furnace = Furnace::new(kind);
        furnace
            .set_slots(&[None, item("coal", 3), item(cooked, 2)], tables, registry)
            .unwrap();
        let mut menu = Menu::furnace(14, &furnace, tables.clone()).unwrap();
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        inventory[11] = item(raw, 7);
        let key = &tables
            .recipe(kind, inventory[11].as_ref().unwrap())
            .unwrap()
            .id;
        for step in 0..5 {
            let mut tag = furnace.to_nbt([-17, 65, 33], registry).unwrap();
            tag.insert("cooking_time_spent", Tag::Int(8));
            if step == 0 {
                tag.insert(
                    "RecipesUsed",
                    Tag::Compound([(key.as_str(), Tag::Int(1))].into_iter().collect()),
                );
            }
            furnace = Furnace::from_nbt(&tag, registry).unwrap();
            let len = u16::from_be_bytes(read(&mut data)) as usize;
            let (name, rest) = data.split_at(len);
            data = rest;
            let name = std::str::from_utf8(name).unwrap();
            let ghost = menu
                .place_cooking_recipe(&mut inventory, name, step >= 2, registry)
                .unwrap();
            assert_eq!([u8::from(ghost)], read(&mut data));
            furnace
                .set_recipe_slots(menu.container(), tables, registry)
                .unwrap();
            assert_eq!(furnace.recipes_used().get(key), Some(&1));
            assert_eq!(
                furnace.data()[2],
                i32::from_be_bytes(read(&mut data)),
                "{name} {step}"
            );
            assert_eq!(
                furnace.data()[3],
                i32::from_be_bytes(read(&mut data)),
                "{name} {step}"
            );
            packet(
                &mut data,
                menu::SET_CONTENT,
                &menu.full_sync(&inventory, registry).unwrap(),
                name,
            );
        }
    }
    assert!(data.is_empty());
}

fn menus(registry: &RegistrySnapshot, tables: &Arc<Furnaces>, mut data: &[u8]) {
    for kind in KINDS {
        let mut menu = Menu::furnace(14, &Furnace::new(kind), tables.clone()).unwrap();
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        packet(
            &mut data,
            menu::OPEN_SCREEN,
            &menu.open_packet("Cook", registry).unwrap(),
            "open",
        );
        for (index, value) in [19990, 20000, 87, 100].into_iter().enumerate() {
            packet(
                &mut data,
                menu::SET_DATA,
                &menu.furnace_data_packet(index as u8, value).unwrap(),
                "data",
            );
        }
        for line in SCRIPT.lines() {
            let fields: Vec<_> = line.split_whitespace().collect();
            let slot: usize = fields[1].parse().unwrap();
            if fields[0] == "set" {
                let item = item(fields[2], fields[3].parse().unwrap());
                if let Some(index) = menu.player_index(slot) {
                    inventory[index] = item;
                } else {
                    menu.set_container_slot(slot, item).unwrap();
                }
            } else {
                let mode = match fields[3] {
                    "PICKUP" => ContainerInput::Pickup,
                    "QUICK_MOVE" => ContainerInput::QuickMove,
                    "SWAP" => ContainerInput::Swap,
                    "THROW" => ContainerInput::Throw,
                    _ => panic!(),
                };
                let click = Click::new(
                    14,
                    menu.state_id().into(),
                    slot as i16,
                    fields[2].parse().unwrap(),
                    mode,
                );
                menu.click(&mut inventory, &click, false, registry).unwrap();
                let bytes = menu.full_sync(&inventory, registry).unwrap();
                packet(
                    &mut data,
                    menu::SET_CONTENT,
                    &bytes,
                    &format!("{kind:?} {line}"),
                );
            }
        }
    }
    assert!(data.is_empty());
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_server_tick_nbt_and_menu_clicks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("script"), SCRIPT).unwrap();
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/furnace/trace.gradle",
        ":canvas-server:rustoliaFurnaceDump",
    ])
    .arg(format!("-PrustoliaFurnaceTrace={}", root.display()))
    .output()
    .expect("start Gradle");
    assert!(
        output.status.success(),
        "Canvas furnace trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let tables = Arc::new(Furnaces::load(VANILLA_FURNACES, registry).unwrap());
    displays(&tables, &fs::read(root.join("displays")).unwrap());
    unlocks::check(root, registry, tables.unlocks(), 107);
    let ticks = fs::read(root.join("ticks")).unwrap();
    let mut data = ticks.as_slice();
    for (index, (input, n, fuel, m)) in [
        ("sand", 6, "stick", 3),
        ("raw_iron", 6, "coal", 1),
        ("beef", 5, "oak_planks", 2),
        ("wet_sponge", 2, "lava_bucket", 1),
        ("cobblestone", 6, "coal", 1),
    ]
    .into_iter()
    .enumerate()
    {
        let mut furnace = Furnace::new(KINDS[index % 3]);
        if index == 4 {
            furnace.set_cook_speed_multiplier(1.7).unwrap();
        }
        furnace
            .set_slots(&[item(input, n), item(fuel, m), None], &tables, registry)
            .unwrap();
        for tick in 0..525 {
            let change = match (index, tick) {
                (0, 320) => Some((1, item("coal", 1))),
                (1, 150) => Some((2, item("iron_ingot", 64))),
                (1, 200) => Some((2, None)),
                (4, 200) => Some((0, item("sand", 5))),
                _ => None,
            };
            if let Some((index, value)) = change {
                let mut current = furnace.slots().clone();
                current[index] = value;
                furnace.set_slots(&current, &tables, registry).unwrap();
            }
            let before = furnace.clone();
            let update = furnace.tick(&tables);
            assert_eq!(update.lit_changed, before.is_lit() != furnace.is_lit());
            assert_eq!(update.slots_changed, before.slots() != furnace.slots());
            let expected = std::array::from_fn(|_| i32::from_be_bytes(read(&mut data)));
            assert_eq!(furnace.data(), expected, "{index} tick {tick}");
            for stack in furnace.slots() {
                let id = i32::from_be_bytes(read(&mut data));
                let [count] = read(&mut data);
                let expected = if id < 0 {
                    None
                } else {
                    item(registry.name("minecraft:item", id as u32).unwrap(), count)
                };
                assert_eq!(*stack, expected, "{index} tick {tick}");
            }
        }
        let nbt = nbt::read_file(
            &fs::read(root.join(format!("{index}.nbt"))).unwrap(),
            Limits::default(),
        )
        .unwrap();
        assert_eq!(Furnace::from_nbt(&nbt, registry).unwrap(), furnace);
        assert_eq!(furnace.to_nbt([-17, 65, 33], registry).unwrap(), nbt);
        awards(&tables, &mut furnace, &mut data);
    }
    assert!(data.is_empty());
    menus(registry, &tables, &fs::read(root.join("menus")).unwrap());
    placement(
        registry,
        &tables,
        &fs::read(root.join("placement")).unwrap(),
    );
}
