use rustolia::brewing::{Brewing, BrewingStand, VANILLA_BREWING};
use rustolia::menu::{self, Click, ContainerInput, Menu};
use rustolia::nbt::{self, Limits};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fs;
use std::path::Path;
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
}

fn compare(path: &Path) {
    let bytes = fs::read(path.join("trace")).unwrap();
    let mut t = Trace(&bytes);
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let tables = Arc::new(Brewing::load(VANILLA_BREWING, r).unwrap());
    let (mut grids, mut hits) = (0, 0);
    while let Some(input) = t.item(r) {
        let reagent = t.item(r).unwrap();
        let result = tables.resolve(&input, &reagent);
        let mut wire = Vec::new();
        menu::write_stack(&mut wire, r, result).unwrap();
        assert_eq!(t.bytes(), wire, "{input:?} + {reagent:?}");
        grids += 1;
        hits += usize::from(result.is_some());
    }
    assert_eq!((grids, hits), (2982, 279));
    for _ in 0..46 {
        let mut inventory = std::array::from_fn(|_| None);
        inventory[0] = t.item(r);
        assert!(inventory[0].as_ref().unwrap().potion().is_some());
        let pred = Click::decode(t.packet(menu::CONTAINER_CLICK), r).unwrap();
        let change = Menu::inventory()
            .click(&mut inventory, &pred, false, r)
            .unwrap();
        assert!(!change.correct_cursor && change.corrections.is_empty());
    }
    for row in 0..6 {
        let mut stand = BrewingStand::default();
        let initial: [Option<Item>; 5] = std::array::from_fn(|_| t.item(r));
        stand.set_slots(&initial, &tables, r).unwrap();
        for tick in 0..440 {
            let mut slots = stand.slots().clone();
            match (row, tick) {
                (4, 20) => slots[3] = Some(Item::new("ghast_tear", 1).unwrap()),
                (5, 10) => slots[3] = Some(Item::new("nether_wart", 1).unwrap()),
                (5, 40) => slots[0] = None,
                _ => (),
            }
            stand.set_slots(&slots, &tables, r).unwrap();
            let step = stand.tick(&tables);
            assert!(step.dropped.is_empty());
            let data = std::array::from_fn(|_| t.int());
            assert_eq!(stand.data(), data, "data at {row} tick {tick}");
            let items = std::array::from_fn(|_| t.item(r));
            assert_eq!(stand.slots(), &items, "slots at {row} tick {tick}");
        }
        let nbt = nbt::read_file(
            &fs::read(path.join(format!("{row}.nbt"))).unwrap(),
            Limits::default(),
        )
        .unwrap();
        assert_eq!(
            stand.to_nbt([-17, 65, 33], r).unwrap(),
            nbt,
            "saved row {row}"
        );
        assert_eq!(
            BrewingStand::from_nbt(&nbt, r)
                .unwrap()
                .to_nbt([-17, 65, 33], r)
                .unwrap(),
            nbt
        );
    }
    let mut menu = Menu::brewing(14, &BrewingStand::default(), tables).unwrap();
    assert_eq!(
        t.packet(menu::OPEN_SCREEN),
        menu.open_brewing_packet(r).unwrap()
    );
    for (index, value) in [217, 19, 400, 20].into_iter().enumerate() {
        assert_eq!(
            t.packet(menu::SET_DATA),
            menu.brewing_data_packet(index as u8, value).unwrap()
        );
    }
    let mut inventory = std::array::from_fn(|_| None);
    for slot in &mut inventory[9..17] {
        *slot = t.item(r);
    }
    for i in 0..20 {
        let index = t.int();
        let c = Click::new(14, -1, index as i16, 0, ContainerInput::QuickMove);
        menu.click(&mut inventory, &c, false, r).unwrap();
        assert_eq!(
            t.packet(menu::SET_CONTENT),
            menu.full_sync(&inventory, r).unwrap(),
            "shift {i} slot {index}"
        );
    }
    assert!(t.0.is_empty());
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_brewing_recipes_ticks_and_menu() {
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
        "parity/brewing/trace.gradle",
        ":canvas-server:rustoliaBrewingDump",
    ])
    .arg(format!("-PrustoliaBrewingTrace={}", dir.path().display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "brewing trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    compare(dir.path());
}
