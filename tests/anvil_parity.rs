use rustolia::anvil::{Anvils, VANILLA_ANVIL, damaged};
use rustolia::chunk::BlockState;
use rustolia::chunk_wire::ChunkIds;
use rustolia::experience::{Experience, SET_EXPERIENCE};
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::player_data::Item;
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
    fn boolean(&mut self) -> bool {
        let n = self.0[0];
        self.0 = &self.0[1..];
        n != 0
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
    fn check(
        &mut self,
        menu: &mut Menu,
        inventory: &Inventory,
        r: &RegistrySnapshot,
        xp: Experience,
        n: usize,
    ) {
        assert_eq!(self.int(), menu.anvil_cost().unwrap(), "case {n} cost");
        assert_eq!(
            self.packet(menu::SET_DATA),
            menu.anvil_cost_packet().unwrap(),
            "case {n} data"
        );
        assert_eq!(
            self.packet(menu::SET_CONTENT),
            menu.full_sync(inventory, r).unwrap(),
            "case {n} slots {:?}",
            menu.container()
        );
        assert_eq!(self.packet(SET_EXPERIENCE), xp.packet(), "case {n} xp");
    }
}

fn codec(t: &mut Trace<'_>, r: &RegistrySnapshot) {
    let stack = t.item(r).unwrap();
    assert_eq!(stack.custom_name().as_deref(), Some("雪🥕"));
    let mut bytes = Vec::new();
    menu::write_stack(&mut bytes, r, Some(&stack)).unwrap();
    assert_eq!(bytes, t.bytes());
    let pred = Click::decode(t.packet(menu::CONTAINER_CLICK), r).unwrap();
    let mut menu = Menu::inventory();
    let mut inventory = std::array::from_fn(|_| None);
    inventory[0] = Some(stack);
    let changes = menu.click(&mut inventory, &pred, false, r).unwrap();
    assert!(!changes.correct_cursor && changes.corrections.is_empty());
    for _ in 0..12 {
        let state = r.block_state(t.int() as u32).unwrap();
        let mut block = BlockState::new(state.name.clone());
        for (k, v) in state.pairs() {
            block = block.with_property(k, v);
        }
        assert_eq!(r.block_id(&damaged(&block).unwrap()), Some(t.int() as u32));
    }
}

fn compare(bytes: &[u8]) {
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let tables = Arc::new(Anvils::load(VANILLA_ANVIL, r).unwrap());
    let mut trace = Trace(bytes);
    codec(&mut trace, r);
    let mut n = 0;
    let mut successes = 0;
    while !trace.0.is_empty() {
        let creative = trace.boolean();
        let mut xp = Experience {
            level: trace.int(),
            progress: 0.5,
            total: 2048,
            ..Default::default()
        };
        let mut inventory = std::array::from_fn(|_| None);
        inventory[0] = trace.item(r);
        inventory[1] = trace.item(r);
        let mut menu = Menu::anvil(14, tables.clone()).unwrap();
        assert_eq!(
            trace.packet(menu::OPEN_SCREEN),
            menu.open_anvil_packet(r).unwrap()
        );
        for slot in [30, 31] {
            let c = Click::new(
                14,
                menu.state_id().into(),
                slot,
                0,
                ContainerInput::QuickMove,
            );
            menu.click_anvil(&mut inventory, &c, creative, r, &mut xp)
                .unwrap();
        }
        trace.check(&mut menu, &inventory, r, xp, n);
        let name = menu::decode_rename(trace.packet(menu::RENAME_ITEM)).unwrap();
        assert_eq!(
            trace.boolean(),
            menu.rename(name, creative, r).unwrap(),
            "case {n} name"
        );
        trace.check(&mut menu, &inventory, r, xp, n);
        let mode = match trace.int() {
            0 => ContainerInput::Pickup,
            1 => ContainerInput::QuickMove,
            2 => ContainerInput::Swap,
            _ => panic!(),
        };
        let c = Click::new(14, menu.state_id().into(), 2, trace.int() as i8, mode);
        let changes = menu
            .click_anvil(&mut inventory, &c, creative, r, &mut xp)
            .unwrap();
        successes += usize::from(changes.anvil_taken);
        trace.check(&mut menu, &inventory, r, xp, n);
        n += 1;
    }
    assert_eq!(n, 566);
    assert!(successes > 200 && successes < n);
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_anvil_inputs_repairs_renames_and_takes() {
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
        "parity/anvil/trace.gradle",
        ":canvas-server:rustoliaAnvilDump",
    ])
    .arg(format!("-PrustoliaAnvilTrace={}", dir.path().display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "anvil trace failed\n{}\n{}",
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
    let mut stone = Item::new("stone", 5).unwrap();
    stone.set_custom_name(Some("雪🥕")).unwrap();
    data.set_stack(0, Some(stone)).unwrap();
    assert_eq!(
        data.into_nbt().get("Inventory"),
        Some(&Tag::List(vec![Tag::Compound(named)]))
    );
    compare(&fs::read(dir.path().join("trace")).unwrap());
}
