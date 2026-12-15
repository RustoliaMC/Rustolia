use rustolia::enchanting::{Enchanting, Enchantment, VANILLA_ENCHANTING};
use rustolia::experience::{Experience, SET_EXPERIENCE};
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
    fn boolean(&mut self) -> bool {
        let n = self.0[0];
        self.0 = &self.0[1..];
        n != 0
    }
    fn packet(&mut self, id: u32) -> &'a [u8] {
        let size = self.int() as usize;
        let (head, tail) = self.0.split_at(size);
        self.0 = tail;
        assert_eq!(u32::from(head[0]), id);
        &head[1..]
    }
    fn item(&mut self, registry: &RegistrySnapshot) -> Item {
        Item::new(
            registry.name("minecraft:item", self.int() as u32).unwrap(),
            1,
        )
        .unwrap()
    }
    fn data(
        &mut self,
        menu: &mut Menu,
        inventory: &Inventory,
        registry: &RegistrySnapshot,
        n: i32,
    ) {
        assert_eq!(
            self.packet(menu::SET_CONTENT),
            menu.full_sync(inventory, registry).unwrap(),
            "case {n} slots"
        );
        for (i, value) in menu.enchanting_data().unwrap().into_iter().enumerate() {
            assert_eq!(
                self.packet(menu::SET_DATA),
                menu.enchanting_data_packet(i as u8, value).unwrap(),
                "case {n} data {i}"
            );
        }
    }
}

fn offers(t: &Enchanting, r: &RegistrySnapshot, bytes: &[u8]) {
    let mut trace = Trace(bytes);
    let mut rows = 0;
    while !trace.0.is_empty() {
        let item = trace.item(r);
        let seed = trace.int();
        let shelves = trace.int() as u8;
        for (index, offer) in t
            .offers(&item, seed, shelves, r)
            .unwrap()
            .into_iter()
            .enumerate()
        {
            let desc = format!(
                "row {rows}, {} seed {seed} shelves {shelves} slot {index}",
                item.id
            );
            assert_eq!(offer.cost, trace.int(), "{desc}");
            let clue = trace.int();
            let level = trace.int();
            assert_eq!(
                offer.clue.map_or(-1, |e| e.id as i32),
                clue,
                "clue for {desc}"
            );
            assert_eq!(
                offer.clue.map_or(-1, |e| e.level as i32),
                level,
                "level for {desc}"
            );
            let choices: Vec<_> = (0..trace.int())
                .map(|_| Enchantment {
                    id: trace.int() as u32,
                    level: trace.int() as u8,
                })
                .collect();
            assert_eq!(offer.enchantments, choices, "choices for {desc}");
        }
        rows += 1;
    }
    assert_eq!(rows, 77 * 21);
}

fn shelves(t: &Enchanting, bytes: &[u8]) {
    let mut trace = Trace(bytes);
    let mut changed = 0;
    for n in 0..48 {
        let states: [u32; 50] = std::array::from_fn(|_| trace.int() as u32);
        let mut previous = 0;
        for enabled in [false, true] {
            let result = t.bookshelves([-72, 64, 95], enabled, |[x, y, z]| {
                Some(states[((z - 95 + 2) * 10 + (y - 64) * 5 + (x + 72 + 2)) as usize])
            });
            assert_eq!(
                i32::from(result),
                trace.int(),
                "shelf layout {n} enabled={enabled}"
            );
            if enabled && previous != result {
                changed += 1;
            }
            previous = result;
        }
    }
    assert!(changed > 0);
    assert!(trace.0.is_empty());
}

fn menus(t: &Arc<Enchanting>, r: &RegistrySnapshot, bytes: &[u8]) {
    let mut trace = Trace(bytes);
    let mut paid = 0;
    let mut free = 0;
    let mut books = 0;
    for n in 0..42 {
        let mut item = trace.item(r);
        let seed = trace.int();
        let shelves = trace.int() as u8;
        let mut xp = Experience {
            seed,
            level: trace.int(),
            total: 3781,
            progress: 0.625,
            score: 123,
        };
        let lapis = trace.int() as u8;
        let creative = trace.boolean();
        let mut random = LegacyRandomSource::new(517 + i64::from(n));
        let mut menu = Menu::enchanting(42, t.clone(), seed, shelves).unwrap();
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        if item.id == "minecraft:book" {
            item.count = 4;
        }
        if r.item_metadata(r.id("minecraft:item", &item.id).unwrap())
            .unwrap()
            .max_damage
            > 0
        {
            item.set_damage(11).unwrap();
        }
        inventory[0] = Some(item);
        if lapis != 0 {
            inventory[1] = Some(Item::new("lapis_lazuli", lapis).unwrap());
        }
        assert_eq!(
            trace.packet(menu::OPEN_SCREEN),
            menu.open_enchanting_packet(r).unwrap()
        );
        for slot in [29, 30] {
            let click = Click::new(
                42,
                menu.state_id().into(),
                slot,
                0,
                ContainerInput::QuickMove,
            );
            menu.click(&mut inventory, &click, creative, r).unwrap();
            trace.data(&mut menu, &inventory, r, n);
        }
        let (id, button) = menu::decode_button(trace.packet(menu::CONTAINER_BUTTON_CLICK)).unwrap();
        assert_eq!(id, 42);
        let applied = menu
            .enchant(button, &mut xp, creative, r, &mut random)
            .unwrap();
        trace.data(&mut menu, &inventory, r, n);
        let next_seed = trace.int();
        assert_eq!(xp.seed, next_seed, "seed {n}");
        assert_eq!(applied, seed != next_seed, "application {n}");
        assert_eq!(random.next_int(), trace.int(), "rng {n}");
        assert_eq!(trace.packet(SET_EXPERIENCE), xp.packet(), "xp {n}");
        assert_eq!(xp.score, 123);
        if applied {
            paid += usize::from(!creative);
            free += usize::from(creative);
            books +=
                usize::from(menu.container()[0].as_ref().unwrap().id == "minecraft:enchanted_book");
        }
        for slot in [0, 1] {
            let click = Click::new(
                42,
                menu.state_id().into(),
                slot,
                0,
                ContainerInput::QuickMove,
            );
            menu.click(&mut inventory, &click, creative, r).unwrap();
            trace.data(&mut menu, &inventory, r, n);
        }
    }
    assert!(paid > 0 && free > 0 && books > 0);
    assert!(trace.0.is_empty());
}

#[test]
#[ignore = "requires vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_enchanting_selection_bookshelves_menu_and_costs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    use rustolia::chunk::{BlockState, ChunkData};
    use rustolia::nbt::{self, Limits};
    use rustolia::region::ChunkPos;
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-2, 2), 4, 1, &[], "minecraft:plains").unwrap();
    chunk
        .set_block(-17, 65, 33, BlockState::new("minecraft:enchanting_table"))
        .unwrap();
    assert!(chunk.set_enchanting_table(-17, 65, 33).unwrap());
    let fields = chunk.enchanting_table(-17, 65, 33).unwrap();
    fs::write(dir.join("rust.nbt"), nbt::write_file(fields).unwrap()).unwrap();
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
        "parity/enchanting/trace.gradle",
        ":canvas-server:rustoliaEnchantingDump",
    ])
    .arg(format!("-PrustoliaEnchantingTrace={}", dir.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "enchanting dump failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let java = nbt::read_file(&fs::read(dir.join("java.nbt")).unwrap(), Limits::default()).unwrap();
    assert_eq!(fields, &java);
    let r = &RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let t = Arc::new(Enchanting::load(VANILLA_ENCHANTING, r).unwrap());
    offers(&t, r, &fs::read(dir.join("offers")).unwrap());
    shelves(&t, &fs::read(dir.join("shelves")).unwrap());
    menus(&t, r, &fs::read(dir.join("menus")).unwrap());
}
