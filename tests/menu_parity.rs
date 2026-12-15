use rustolia::chunk::{BlockState, CHEST_SLOTS, ChunkData};
use rustolia::menu::{self, Click, Inventory, Menu};
use rustolia::nbt::{self, Limits, Tag};
use rustolia::player_data::Item;
use rustolia::region::ChunkPos;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fmt::Write;
use std::fs;
use std::process::Command;

fn script() -> String {
    let mut cases = String::from(
        "open 3
set 0 stone 19
set 1 stone 62
set 2 dirt 64
set 3 diamond_pickaxe 1 131
set 27 stone 12
set 62 stone 61
click 0 1 PICKUP
click 1 0 PICKUP
click 4 1 PICKUP
click -999 1 PICKUP
click 5 0 PICKUP
click 1 0 QUICK_MOVE
click 27 1 QUICK_MOVE
click 3 0 PICKUP
click 1 0 PICKUP
click 3 0 SWAP
click 2 40 SWAP
click 0 0 THROW
click 0 1 THROW
click 4 2 CLONE
click 4 2 CLONE creative
click -999 0 PICKUP creative
click 4 0 PICKUP
click 4 0 PICKUP_ALL
click 4 0 PICKUP
open 6
set 0 stone 43
set 1 stone 63
set 2 dirt 1
click 0 0 PICKUP
click -999 0 QUICK_CRAFT
click 1 1 QUICK_CRAFT
click 1 1 QUICK_CRAFT
click 2 1 QUICK_CRAFT
click 3 1 QUICK_CRAFT
click 4 1 QUICK_CRAFT
click -999 2 QUICK_CRAFT
click -999 4 QUICK_CRAFT
click 3 5 QUICK_CRAFT
click 5 5 QUICK_CRAFT
click 54 5 QUICK_CRAFT
click -999 6 QUICK_CRAFT
click -999 8 QUICK_CRAFT creative
click 6 9 QUICK_CRAFT creative
click 7 9 QUICK_CRAFT creative
click -999 10 QUICK_CRAFT creative
click 4 0 PICKUP
click -999 4 QUICK_CRAFT
click 8 5 QUICK_CRAFT
click -999 6 QUICK_CRAFT
click 89 1 PICKUP_ALL
click -999 0 PICKUP
open 0
set 9 iron_helmet 1
set 10 iron_boots 1
set 11 shield 1
set 12 carved_pumpkin 4
set 13 stone 45
set 14 diamond_pickaxe 1 204
set 36 dirt 20
click 9 0 QUICK_MOVE
click 10 1 QUICK_MOVE
click 11 0 QUICK_MOVE
click 5 0 QUICK_MOVE
click 12 0 QUICK_MOVE
click 13 0 QUICK_MOVE
click 14 40 SWAP
click 14 0 PICKUP
click 2 0 PICKUP
click 2 0 QUICK_MOVE
click 36 0 PICKUP
click 8 0 PICKUP
click -999 0 PICKUP
click 45 0 QUICK_MOVE
",
    );
    // A deterministic mix of repeated actions on each generic menu size.
    let mut seed = 42_u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 8
    };
    for rows in 1..=6 {
        writeln!(&mut cases, "open {rows}").unwrap();
        for i in 0..rows * 9 + 36 {
            if next() % 3 == 0 {
                continue;
            }
            let id = ["dirt", "stone", "stone", "glass", "snowball"][(next() % 5) as usize];
            let count = 1 + next() % (if id == "snowball" { 16 } else { 64 });
            writeln!(&mut cases, "set {i} {id} {count}").unwrap();
        }
        for _ in 0..50 {
            let slot = next() % (rows * 9 + 36);
            let (mode, button) = match next() % 8 {
                0 => ("QUICK_MOVE", next() % 2),
                1 => ("THROW", next() % 2),
                2 => ("SWAP", next() % 9),
                3 => ("SWAP", 40),
                4 => ("PICKUP_ALL", next() % 2),
                5 => ("CLONE creative", 2),
                _ => ("PICKUP", next() % 2),
            };
            writeln!(&mut cases, "click {slot} {button} {mode}").unwrap();
        }
    }
    cases
}

fn read<'a>(stream: &mut &'a [u8], id: u32) -> &'a [u8] {
    let size = u32::from_be_bytes(stream[..4].try_into().unwrap()) as usize;
    let (packet, rest) = stream[4..].split_at(size);
    *stream = rest;
    assert_eq!(u32::from(packet[0]), id);
    &packet[1..]
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_clicks_inventory_and_all_six_chest_layouts_match_wire_updates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let mut chunk =
        ChunkData::new_flat(ChunkPos::new(-2, 2), 4, 1, &[], "minecraft:plains").unwrap();
    chunk
        .set_block(-17, 65, 33, BlockState::new("minecraft:chest"))
        .unwrap();
    let mut slots = vec![None; CHEST_SLOTS];
    slots[0] = Some(Item::new("stone", 42).unwrap());
    let mut tool = Item::new("diamond_pickaxe", 1).unwrap();
    tool.set_damage(131).unwrap();
    slots[26] = Some(tool);
    chunk.set_chest(-17, 65, 33, &slots, &registry).unwrap();
    let Tag::Compound(fields) = &chunk.block_entities().unwrap()[0] else {
        panic!()
    };
    fs::write(root.join("rust.nbt"), nbt::write_file(fields).unwrap()).unwrap();
    let cases = script();
    fs::write(root.join("script"), &cases).unwrap();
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
        "parity/menu/trace.gradle",
        ":canvas-server:rustoliaMenuTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", root.display()))
    .output()
    .expect("start Gradle");
    assert!(
        output.status.success(),
        "Canvas menu trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let tag = nbt::read_file(&fs::read(root.join("java.nbt")).unwrap(), Limits::default()).unwrap();
    slots[0] = None;
    slots[12] = Some(Item::new("dirt", 17).unwrap());
    chunk.set_chest(-17, 65, 33, &slots, &registry).unwrap();
    assert_eq!(
        chunk.block_entities().unwrap(),
        &[Tag::Compound(tag.clone())]
    );
    let mut raw = chunk.into_nbt();
    raw.insert("block_entities", Tag::List(vec![Tag::Compound(tag)]));
    let loaded = ChunkData::from_nbt(raw).unwrap();
    assert_eq!(loaded.chest(-17, 65, 33, &registry).unwrap(), slots);
    let bytes = fs::read(root.join("trace")).unwrap();
    let mut stream = bytes.as_slice();
    let mut menu = Menu::inventory();
    let mut inventory: Inventory = std::array::from_fn(|_| None);
    for (i, line) in cases.lines().enumerate() {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        match fields[0] {
            "open" => {
                let rows = fields[1].parse::<u8>().unwrap();
                inventory.fill(None);
                if rows == 0 {
                    menu = Menu::inventory();
                    continue;
                }
                menu = Menu::chest(12, rows, vec![]).unwrap();
                assert_eq!(
                    menu.open_packet("Chest Ω", &registry).unwrap(),
                    read(&mut stream, menu::OPEN_SCREEN)
                );
                assert_eq!(menu.close_packet(), read(&mut stream, menu::CLOSE_SCREEN));
                assert_eq!(
                    menu::decode_close(read(&mut stream, menu::CONTAINER_CLOSE)).unwrap(),
                    12
                );
            }
            "set" => {
                let slot = fields[1].parse().unwrap();
                let mut item = Item::new(fields[2], fields[3].parse().unwrap()).unwrap();
                if let Some(damage) = fields.get(4) {
                    item.set_damage(damage.parse().unwrap()).unwrap();
                }
                if let Some(index) = menu.player_index(slot) {
                    inventory[index] = Some(item);
                } else {
                    menu.set_container_slot(slot, Some(item)).unwrap();
                }
            }
            "click" => {
                let click =
                    Click::decode(read(&mut stream, menu::CONTAINER_CLICK), &registry).unwrap();
                assert_eq!(click.container_id, menu.id());
                assert_eq!(click.slot, fields[1].parse::<i16>().unwrap());
                assert_eq!(click.button, fields[2].parse::<i8>().unwrap());
                let changes = menu
                    .click(&mut inventory, &click, fields.len() > 4, &registry)
                    .unwrap();
                assert!(!changes.ignored && !changes.resync, "{i} {line}");
                assert_eq!(
                    menu.full_sync(&inventory, &registry).unwrap(),
                    read(&mut stream, menu::SET_CONTENT),
                    "{i} {line}"
                );
                assert_eq!(
                    menu.slot_sync(click.slot.max(0) as usize, &inventory, &registry)
                        .unwrap(),
                    read(&mut stream, menu::SET_SLOT),
                    "{i} {line}"
                );
                assert_eq!(
                    menu.cursor_sync(&registry).unwrap(),
                    read(&mut stream, menu::SET_CURSOR_ITEM),
                    "{i} {line}"
                );
                let mut offhand = vec![40];
                menu::write_stack(&mut offhand, &registry, inventory[40].as_ref()).unwrap();
                assert_eq!(offhand, read(&mut stream, 110), "{i} {line}");
                assert!(
                    changes.corrections.is_empty() && !changes.correct_cursor,
                    "{i} {line} {changes:?}"
                );
            }
            other => panic!("bad script line {other}"),
        }
    }
    assert!(stream.is_empty());
}
