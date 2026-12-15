use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::stonecutter::{Stonecutters, UPDATE_RECIPES, VANILLA_STONECUTTER};
use std::collections::BTreeMap;
use std::fs;
use std::process::Command;
use std::sync::Arc;

struct Trace<'a>(&'a [u8]);
impl<'a> Trace<'a> {
    fn int(&mut self) -> i32 {
        let (head, tail) = self.0.split_at(4);
        self.0 = tail;
        i32::from_be_bytes(head.try_into().unwrap())
    }
    fn bytes(&mut self) -> &'a [u8] {
        let size = self.int() as usize;
        let (head, tail) = self.0.split_at(size);
        self.0 = tail;
        head
    }
    fn packet(&mut self, id: u32) -> &'a [u8] {
        let mut head = self.bytes();
        assert_eq!(varint(&mut head), id);
        head
    }
    fn check(&mut self, menu: &mut Menu, inventory: &Inventory, r: &RegistrySnapshot, n: usize) {
        assert_eq!(
            self.int() as usize,
            menu.stonecutter_options().len(),
            "visible options in case {n}"
        );
        assert_eq!(
            self.packet(menu::SET_DATA),
            menu.stonecutter_data_packet().unwrap(),
            "selected index in case {n}"
        );
        assert_eq!(
            self.packet(menu::SET_CONTENT),
            menu.full_sync(inventory, r).unwrap(),
            "case {n} slots {:?}",
            menu.container()
        );
    }
}

fn varint(bytes: &mut &[u8]) -> u32 {
    let mut value = 0;
    for shift in [0, 7, 14, 21, 28] {
        let (b, left) = bytes.split_first().unwrap();
        *bytes = left;
        value |= u32::from(*b & 127) << shift;
        if b & 128 == 0 {
            return value;
        }
    }
    panic!("invalid VarInt");
}

// Java's property sets have no defined iteration order. Compare their
// memberships, then compare the entire ordered selection list byte for byte.
fn property_sets(bytes: &mut &[u8]) -> BTreeMap<String, Vec<u32>> {
    let mut sets = BTreeMap::new();
    for _ in 0..varint(bytes) {
        let len = varint(bytes) as usize;
        let (key, rest) = bytes.split_at(len);
        *bytes = rest;
        let mut members: Vec<_> = (0..varint(bytes)).map(|_| varint(bytes)).collect();
        members.sort_unstable();
        assert!(
            sets.insert(String::from_utf8(key.to_vec()).unwrap(), members)
                .is_none()
        );
    }
    assert_eq!(sets.len(), 9);
    sets
}

fn compare(bytes: &[u8]) {
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let tables = Arc::new(Stonecutters::load(VANILLA_STONECUTTER, r).unwrap());
    let mut trace = Trace(bytes);
    let mut java = trace.packet(UPDATE_RECIPES);
    let mut rust = tables.update_packet();
    assert_eq!(property_sets(&mut java), property_sets(&mut rust));
    assert_eq!(java, rust);
    assert_eq!(varint(&mut rust), 351);
    let mut row = 0;
    while !trace.0.is_empty() {
        let mut inventory = std::array::from_fn(|_| None);
        let name = r.name("minecraft:item", trace.int() as u32).unwrap();
        inventory[0] = Some(Item::new(name, trace.int() as u8).unwrap());
        let mut menu = Menu::stonecutter(14, tables.clone()).unwrap();
        assert_eq!(
            trace.packet(menu::OPEN_SCREEN),
            menu.open_stonecutter_packet(r).unwrap()
        );
        trace.check(&mut menu, &inventory, r, row);
        let shift = Click::new(14, -1, 29, 0, ContainerInput::QuickMove);
        menu.click(&mut inventory, &shift, false, r).unwrap();
        trace.check(&mut menu, &inventory, r, row);
        let (id, index) = menu::decode_button(trace.packet(menu::CONTAINER_BUTTON_CLICK)).unwrap();
        assert_eq!(id, menu.id());
        menu.select_stonecutter(index);
        let fill = trace.int() as u8;
        if fill != 0 {
            inventory[..36].fill(Some(Item::new("dirt", 64).unwrap()));
            inventory[8] = Some(Item::new("stone_slab", fill).unwrap());
        }
        trace.check(&mut menu, &inventory, r, row);
        let mode = match trace.int() {
            0 => ContainerInput::Pickup,
            1 => ContainerInput::QuickMove,
            2 => ContainerInput::Swap,
            4 => ContainerInput::Throw,
            _ => panic!(),
        };
        let click = Click::new(id, -1, 1, trace.int() as i8, mode);
        let change = menu.click(&mut inventory, &click, false, r).unwrap();
        assert_eq!(change.dropped.len(), trace.int() as usize, "drops in {row}");
        for item in change.dropped {
            assert_eq!(
                Some(item.id.as_str()),
                r.name("minecraft:item", trace.int() as u32)
            );
            assert_eq!(item.count, trace.int() as u8);
        }
        trace.check(&mut menu, &inventory, r, row);
        let shift = Click::new(id, -1, 0, 0, ContainerInput::QuickMove);
        menu.click(&mut inventory, &shift, false, r).unwrap();
        trace.check(&mut menu, &inventory, r, row);
        row += 1;
    }
    assert_eq!(row, 359);
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_stonecutter_recipes_selection_and_takes() {
    let dir = tempfile::tempdir().unwrap();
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
        "parity/stonecutter/trace.gradle",
        ":canvas-server:rustoliaStonecutterDump",
    ])
    .arg(format!(
        "-PrustoliaStonecutterTrace={}",
        dir.path().display()
    ))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "stonecutter trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    compare(&fs::read(dir.path().join("trace")).unwrap());
}
