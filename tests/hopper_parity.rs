use rustolia::brewing::{Brewing, BrewingStand, VANILLA_BREWING};
use rustolia::chunk::{BlockState, CHEST_SLOTS, ChestPair, Hopper};
use rustolia::furnace::{Furnace, Furnaces, VANILLA_FURNACES};
use rustolia::hopper::{self, Endpoint};
use rustolia::menu::{self, Click, ContainerInput, Inventory, Menu};
use rustolia::nbt::{self, Compound, Limits, Tag};
use rustolia::player_data::Item;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::storage::Compression;
use serde::Deserialize;
use std::fs;
use std::path::Path;
use std::process::Command;

type Stack = (String, u8);
type Slots = Vec<(usize, Stack)>;

fn item((name, count): &Stack) -> Item {
    Item::new(name, *count).unwrap()
}

fn slots(size: usize, entries: &Slots) -> Vec<Option<Item>> {
    let mut result = vec![None; size];
    for (i, entry) in entries {
        assert!(result[*i].replace(item(entry)).is_none());
    }
    result
}

fn packet(id: u32, hex: &str) -> Vec<u8> {
    assert!(hex.len().is_multiple_of(2));
    let mut data = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap());
    assert_eq!(u32::from(data.next().unwrap()), id);
    data.collect()
}

#[derive(Deserialize)]
struct Action {
    slot: i16,
    button: i8,
    click: String,
    before: Slots,
    cursor: Option<Stack>,
    after: Slots,
    carried: Option<Stack>,
    open: String,
    prediction: String,
    content: String,
}

fn menu_trace(root: &Path, registry: &RegistrySnapshot) -> usize {
    let mut menu = Menu::hopper(14, vec![None; 5]).unwrap();
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    let rows = fs::read_to_string(root.join("menu.jsonl")).unwrap();
    for (i, line) in rows.lines().enumerate() {
        let row: Action = serde_json::from_str(line).unwrap();
        if i == 0 {
            for (index, stack) in &row.before {
                if let Some(j) = menu.player_index(*index) {
                    inventory[j] = Some(item(stack));
                } else {
                    menu.set_container_slot(*index, Some(item(stack))).unwrap();
                }
            }
        }
        let check = |menu: &Menu, inventory: &Inventory, items: &Slots, cursor: &Option<Stack>| {
            for (slot, expected) in slots(41, items).iter().enumerate() {
                assert_eq!(
                    menu.slot(slot, inventory),
                    Some(expected),
                    "click {i} slot {slot}"
                );
            }
            assert_eq!(
                menu.cursor(),
                cursor.as_ref().map(item).as_ref(),
                "click {i}"
            );
        };
        check(&menu, &inventory, &row.before, &row.cursor);
        assert_eq!(
            menu.open_hopper_packet(registry).unwrap(),
            packet(menu::OPEN_SCREEN, &row.open)
        );
        let click =
            Click::decode(&packet(menu::CONTAINER_CLICK, &row.prediction), registry).unwrap();
        let action = match row.click.as_str() {
            "QUICK_MOVE" => ContainerInput::QuickMove,
            "PICKUP" => ContainerInput::Pickup,
            "SWAP" => ContainerInput::Swap,
            name => panic!("unexpected input {name}"),
        };
        assert_eq!(
            (click.slot, click.button, click.input),
            (row.slot, row.button, action)
        );
        let changes = menu.click(&mut inventory, &click, false, registry).unwrap();
        assert!(!changes.ignored && !changes.resync && changes.dropped.is_empty());
        assert!(
            !changes.correct_cursor && changes.corrections.is_empty(),
            "click {i}"
        );
        check(&menu, &inventory, &row.after, &row.carried);
        assert_eq!(
            menu.full_sync(&inventory, registry).unwrap(),
            packet(menu::SET_CONTENT, &row.content),
            "click {i}"
        );
    }
    rows.lines().count()
}

#[derive(Deserialize)]
struct Half {
    pos: [i32; 3],
    side: String,
    facing: String,
    slots: Slots,
}

#[derive(Deserialize)]
struct State {
    id: String,
    slots: Slots,
    halves: Option<[Half; 2]>,
    cooldown: Option<i32>,
    ticked: Option<bool>,
}

impl State {
    // Check both physical inventories and their order against the actual
    // CompoundContainer before and after each transfer.
    fn storage(&self) -> Vec<Option<Item>> {
        let Some(halves) = &self.halves else {
            return slots(CHEST_SLOTS, &self.slots);
        };
        assert_eq!(self.id, "minecraft:chest");
        let positions = halves.each_ref().map(|half| half.pos);
        let mut combined = Vec::with_capacity(CHEST_SLOTS * 2);
        for half in halves {
            let block = BlockState::new(self.id.as_str())
                .with_property("type", half.side.as_str())
                .with_property("facing", half.facing.as_str());
            let pair = ChestPair::from_half(half.pos, &block).unwrap();
            assert_eq!(pair.positions(), positions);
            combined.extend(slots(CHEST_SLOTS, &half.slots));
        }
        assert_eq!(combined, slots(CHEST_SLOTS * 2, &self.slots));
        combined
    }
}

enum Neighbor {
    Plain(Vec<Option<Item>>),
    Hopper(Hopper, bool),
    Furnace(Furnace),
    Stand(BrewingStand),
}

impl Neighbor {
    fn load(row: &State, registry: &RegistrySnapshot) -> Self {
        // The stand can already hold an empty bottle in the ingredient
        // slot after brewing. A player could not place it there manually.
        let saved = || {
            let items = row.slots.iter().map(|(i, (name, count))| {
                let mut fields = Compound::new();
                fields.insert("Slot", Tag::Byte(*i as i8));
                fields.insert("id", Tag::String(name.as_str().into()));
                fields.insert("count", Tag::Int(i32::from(*count)));
                Tag::Compound(fields)
            });
            let mut root = Compound::new();
            root.insert("id", Tag::String(row.id.as_str().into()));
            root.insert("Items", Tag::List(items.collect()));
            root
        };
        match row.id.as_str() {
            "minecraft:barrel" | "minecraft:chest" => Self::Plain(row.storage()),
            "minecraft:hopper" => Self::Hopper(
                Hopper {
                    slots: slots(5, &row.slots).try_into().unwrap(),
                    cooldown: row.cooldown.unwrap(),
                },
                row.ticked.unwrap(),
            ),
            "minecraft:furnace" => Self::Furnace(Furnace::from_nbt(&saved(), registry).unwrap()),
            "minecraft:brewing_stand" => {
                Self::Stand(BrewingStand::from_nbt(&saved(), registry).unwrap())
            }
            id => panic!("unexpected container {id}"),
        }
    }

    fn endpoint<'a>(&'a mut self, furnaces: &'a Furnaces, brewing: &'a Brewing) -> Endpoint<'a> {
        match self {
            Self::Plain(items) => Endpoint::Plain(items),
            Self::Hopper(hopper, ticked) => Endpoint::Hopper(hopper, *ticked),
            Self::Furnace(furnace) => Endpoint::Furnace(furnace, furnaces),
            Self::Stand(stand) => Endpoint::Brewing(stand, brewing),
        }
    }

    fn check(&self, row: &State, name: &str) {
        let items: &[Option<Item>] = match self {
            Self::Plain(items) => {
                assert_eq!(items, &row.storage(), "{name}");
                return;
            }
            Self::Hopper(hopper, _) => {
                assert_eq!(Some(hopper.cooldown), row.cooldown, "{name}");
                &hopper.slots
            }
            Self::Furnace(furnace) => furnace.slots(),
            Self::Stand(stand) => stand.slots(),
        };
        assert_eq!(items, slots(items.len(), &row.slots), "{name}");
    }
}

#[derive(Deserialize)]
struct Transfer {
    name: String,
    enabled: bool,
    facing: String,
    check: i32,
    amount: i32,
    transfer: i32,
    cooldown_when_full: bool,
    before: String,
    after: String,
    source: State,
    target: State,
    source_after: State,
    target_after: State,
}

fn saved(path: &Path) -> Compound {
    let bytes = Compression::Gzip
        .decode(&fs::read(path).unwrap(), 1 << 20)
        .unwrap();
    nbt::read_file(&bytes, Limits::default()).unwrap()
}

fn transfer_trace(root: &Path, registry: &RegistrySnapshot) -> usize {
    let furnaces = Furnaces::load(VANILLA_FURNACES, registry).unwrap();
    let brewing = Brewing::load(VANILLA_BREWING, registry).unwrap();
    let rows = fs::read_to_string(root.join("transfer.jsonl")).unwrap();
    for line in rows.lines() {
        let row: Transfer = serde_json::from_str(line).unwrap();
        let name = &row.name;
        assert_eq!(
            (row.check, row.amount, row.transfer, row.cooldown_when_full),
            (1, 1, 8, true)
        );
        let facing = match row.facing.as_str() {
            "east" => 5,
            "down" => 0,
            face => panic!("unexpected facing {face}"),
        };
        let before = saved(&root.join(row.before));
        let mut hopper = Hopper::from_nbt(&before, registry).unwrap();
        let save = |hopper: &Hopper| hopper.to_nbt([47, 64, 40], registry).unwrap();
        assert_eq!(save(&hopper), before, "{name}");
        let mut source = Neighbor::load(&row.source, registry);
        let mut target = Neighbor::load(&row.target, registry);
        let moved = hopper::tick(
            &mut hopper,
            row.enabled,
            facing,
            Some(target.endpoint(&furnaces, &brewing)),
            Some(source.endpoint(&furnaces, &brewing)),
            registry,
        )
        .unwrap();
        assert_eq!(
            moved,
            row.source.slots != row.source_after.slots
                || row.target.slots != row.target_after.slots,
            "{name}"
        );
        source.check(&row.source_after, name);
        target.check(&row.target_after, name);
        assert_eq!(save(&hopper), saved(&root.join(row.after)), "{name}");
    }
    rows.lines().count()
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas, registry, furnace and brewing snapshots"]
fn canvas_hopper_clicks_and_transfers_match_saved_state() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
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
        "parity/hopper/trace.gradle",
        ":canvas-server:rustoliaHopperTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", root.display()))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    assert_eq!(menu_trace(root, &registry), 12);
    assert_eq!(transfer_trace(root, &registry), 30);
}
