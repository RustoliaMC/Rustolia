use rustolia::grindstone::{Grindstones, VANILLA_GRINDSTONE};
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::player_data::Item;
use rustolia::random::{LegacyRandomSource, RandomSource};
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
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
        let head = self.bytes();
        assert_eq!(u32::from(head[0]), id);
        &head[1..]
    }
    fn item(&mut self, registry: &RegistrySnapshot) -> Option<Item> {
        let id = self.int();
        if id == -1 {
            return None;
        }
        let mut item = Item::new(
            registry.name("minecraft:item", id as u32).unwrap(),
            self.int() as u8,
        )
        .unwrap();
        assert!(menu::read_patch(self.bytes(), registry, &mut item).unwrap());
        Some(item)
    }
    fn check(&mut self, menu: &mut Menu, inventory: &Inventory, r: &RegistrySnapshot, n: usize) {
        assert_eq!(
            self.packet(menu::SET_CONTENT),
            menu.full_sync(inventory, r).unwrap(),
            "case {n} slots {:?}",
            menu.container()
        );
    }
}
fn compare(bytes: &[u8]) {
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let tables = Arc::new(Grindstones::load(VANILLA_GRINDSTONE, r).unwrap());
    let mut trace = Trace(bytes);
    let mut random = LegacyRandomSource::new(2026);
    let mut rows = 0;
    let mut positive = 0;
    while !trace.0.is_empty() {
        let mut inventory = std::array::from_fn(|_| None);
        inventory[0] = trace.item(r);
        inventory[1] = trace.item(r);
        let mut menu = Menu::grindstone(14, tables.clone()).unwrap();
        assert_eq!(
            trace.packet(menu::OPEN_SCREEN),
            menu.open_grindstone_packet(r).unwrap()
        );
        for slot in [30, 31] {
            let c = Click::new(
                14,
                menu.state_id().into(),
                slot,
                0,
                ContainerInput::QuickMove,
            );
            let change = menu.click(&mut inventory, &c, false, r).unwrap();
            assert!(change.grindstone_taken.is_none());
            trace.check(&mut menu, &inventory, r, rows);
        }
        let amount = trace.int();
        let next = trace.int();
        let mode = match trace.int() {
            0 => ContainerInput::Pickup,
            1 => ContainerInput::QuickMove,
            2 => ContainerInput::Swap,
            _ => panic!(),
        };
        let c = Click::new(14, menu.state_id().into(), 2, trace.int() as i8, mode);
        let change = menu.click(&mut inventory, &c, false, r).unwrap();
        let award = change
            .grindstone_taken
            .map_or(-1, |xp| xp.sample(&mut random));
        assert_eq!(amount, award, "XP in row {rows}");
        assert_eq!(random.next_int(), next, "RNG in row {rows}");
        positive += usize::from(award > 0);
        trace.check(&mut menu, &inventory, r, rows);
        rows += 1;
    }
    assert_eq!(rows, 478);
    assert!(positive > 300 && positive < rows);
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_grindstone_disenchantment_repair_and_experience() {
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
        "parity/grindstone/trace.gradle",
        ":canvas-server:rustoliaGrindstoneDump",
    ])
    .arg(format!(
        "-PrustoliaGrindstoneTrace={}",
        dir.path().display()
    ))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "grindstone trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    compare(&fs::read(dir.path().join("trace")).unwrap());
}
