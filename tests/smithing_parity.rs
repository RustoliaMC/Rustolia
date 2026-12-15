use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::smithing::{Smithing, VANILLA_SMITHING};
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
            self.packet(menu::SET_DATA),
            menu.smithing_error_packet().unwrap(),
            "error flag in case {n}"
        );
        assert_eq!(
            self.packet(menu::SET_CONTENT),
            menu.full_sync(inventory, r).unwrap(),
            "case {n} slots {:?}",
            menu.container()
        );
    }
}
fn codec(t: &mut Trace<'_>, r: &RegistrySnapshot) {
    let stack = t.item(r).unwrap();
    assert_eq!(stack.trim().unwrap().material, "minecraft:amethyst");
    assert_eq!(stack.trim().unwrap().pattern, "minecraft:coast");
    let mut bytes = Vec::new();
    menu::write_stack(&mut bytes, r, Some(&stack)).unwrap();
    assert_eq!(bytes, t.bytes());
    let pred = Click::decode(t.packet(menu::CONTAINER_CLICK), r).unwrap();
    let mut menu = Menu::inventory();
    let mut inventory = std::array::from_fn(|_| None);
    inventory[0] = Some(stack);
    let changes = menu.click(&mut inventory, &pred, false, r).unwrap();
    assert!(!changes.correct_cursor && changes.corrections.is_empty());
}
fn compare(bytes: &[u8]) {
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let tables = Arc::new(Smithing::load(VANILLA_SMITHING, r).unwrap());
    let mut trace = Trace(bytes);
    codec(&mut trace, r);
    let (mut cases, mut outputs) = (0, 0);
    for a in tables.accepted(0) {
        for b in tables.accepted(1) {
            for c in tables.accepted(2) {
                let [template, base, addition] = [a, b, c].map(|name| Item::new(name, 1).unwrap());
                let result = tables.resolve(&template, &base, &addition, r).unwrap();
                let mut bytes = Vec::new();
                menu::write_stack(&mut bytes, r, result.as_ref()).unwrap();
                assert_eq!(trace.bytes(), bytes, "grid {a} {b} {c}");
                cases += 1;
                outputs += usize::from(result.is_some());
            }
        }
    }
    assert_eq!((cases, outputs), (7733, 5754));
    let mut rows = 0;
    while !trace.0.is_empty() {
        let mut inventory = std::array::from_fn(|_| None);
        for slot in &mut inventory[..3] {
            *slot = trace.item(r);
        }
        let mut menu = Menu::smithing(14, tables.clone()).unwrap();
        assert_eq!(
            trace.packet(menu::OPEN_SCREEN),
            menu.open_smithing_packet(r).unwrap()
        );
        for slot in [31, 32, 33] {
            let c = Click::new(
                14,
                menu.state_id().into(),
                slot,
                0,
                ContainerInput::QuickMove,
            );
            menu.click(&mut inventory, &c, false, r).unwrap();
            trace.check(&mut menu, &inventory, r, rows);
        }
        let mode = match trace.int() {
            0 => ContainerInput::Pickup,
            1 => ContainerInput::QuickMove,
            2 => ContainerInput::Swap,
            _ => panic!(),
        };
        let c = Click::new(14, menu.state_id().into(), 3, trace.int() as i8, mode);
        menu.click(&mut inventory, &c, false, r).unwrap();
        trace.check(&mut menu, &inventory, r, rows);
        rows += 1;
    }
    assert_eq!(rows, 489);
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_smithing_transform_trim_and_menu() {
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
        "parity/smithing/trace.gradle",
        ":canvas-server:rustoliaSmithingDump",
    ])
    .arg(format!("-PrustoliaSmithingTrace={}", dir.path().display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "smithing trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    use rustolia::nbt::{self, Limits, Tag};
    use rustolia::player_data::{PlayerData, PlayerPose};
    let named = nbt::read_file(
        &fs::read(dir.path().join("java.nbt")).unwrap(),
        Limits::default(),
    )
    .unwrap();
    let mut data = PlayerData::new_creative("LocalPlayer", [3; 16], PlayerPose::default()).unwrap();
    let r = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let mut armor = Item::new("diamond_chestplate", 1).unwrap();
    armor.set_trim("amethyst", "coast", &r).unwrap();
    data.set_stack(0, Some(armor)).unwrap();
    assert_eq!(
        data.into_nbt().get("Inventory"),
        Some(&Tag::List(vec![Tag::Compound(named)]))
    );
    compare(&fs::read(dir.path().join("trace")).unwrap());
}
