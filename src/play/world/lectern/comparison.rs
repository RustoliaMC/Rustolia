//! Replay the storage and menu operations on detached lecterns. Button
//! dispatch here exercises the native page calculation and packet builders,
//! not live owner handoff, block updates, reach or plugin events.
use super::button_page;
use crate::chunk::Lectern;
use crate::menu::{self, Inventory, Menu};
use crate::nbt::{self, Limits};
use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde::Deserialize;
use std::path::Path;
use std::process::Command;
use std::{fs, io};

#[derive(Debug, Deserialize, PartialEq)]
struct State {
    book: bool,
    page: i32,
    signal: u8,
    comparator: u8,
}

fn state(value: &Lectern) -> State {
    State {
        book: value.has_book(),
        page: value.page,
        signal: value.signal(),
        comparator: value.comparator_output(),
    }
}

#[derive(Deserialize)]
struct Save {
    pages: i32,
    fresh: State,
    saved: State,
    loaded: State,
    turns: Vec<State>,
}

fn storage(root: &Path, registry: &RegistrySnapshot) -> io::Result<Vec<Lectern>> {
    let rows = fs::read_to_string(root.join("saves.jsonl"))?;
    assert_eq!(rows.lines().count(), 7);
    let mut snapshots = Vec::new();
    for (i, line) in rows.lines().enumerate() {
        let row: Save = serde_json::from_str(line)?;
        let bytes = fs::read(root.join(format!("{i}.nbt")))?;
        let tag = nbt::read_file(&bytes, Limits::default()).unwrap();
        let mut loaded = Lectern::from_nbt(&tag, registry)?;
        assert_eq!(loaded.page_count(), row.pages);
        assert_eq!(state(&loaded), row.loaded, "loaded {i}");
        let mut fresh = Lectern::default();
        fresh.set_book(loaded.book.clone(), registry)?;
        assert_eq!(state(&fresh), row.fresh, "new {i}");
        if row.pages > 1 {
            fresh.set_page(row.pages / 2);
        }
        assert_eq!(state(&fresh), row.saved, "saved {i}");
        assert_eq!(fresh.to_nbt([-17, 64, 31], registry)?, tag, "saved {i}");
        snapshots.push(fresh);
        let turns = [-9, 0, 1, 3, 8, 15, 1000];
        assert_eq!(turns.len(), row.turns.len());
        for (page, expected) in turns.into_iter().zip(row.turns) {
            let changed = loaded.page != expected.page;
            assert_eq!(loaded.set_page(page), changed);
            assert_eq!(state(&loaded), expected, "case {i} page {page}");
        }
    }
    Ok(snapshots)
}

#[derive(Deserialize)]
struct Click {
    source: usize,
    request: String,
    build: bool,
    accepted: bool,
    after: State,
    taken: bool,
    sent: Vec<String>,
}

fn bytes(hex: &str) -> Vec<u8> {
    assert!(hex.len().is_multiple_of(2));
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn packet(id: u32, body: Vec<u8>) -> Vec<u8> {
    assert!(id < 128);
    let mut data = vec![id as u8];
    data.extend(body);
    data
}

fn buttons(root: &Path, registry: &RegistrySnapshot, snapshots: &[Lectern]) -> io::Result<()> {
    let rows = fs::read_to_string(root.join("buttons.jsonl"))?;
    let rows = rows
        .lines()
        .map(serde_json::from_str::<Click>)
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(rows.len(), 22);
    assert_eq!(rows.iter().map(|c| c.sent.len()).sum::<usize>(), 22);
    for sequence in rows.as_chunks::<11>().0 {
        let source = sequence[0].source;
        let mut value = snapshots[source].clone();
        let book = value.book.clone().unwrap();
        let mut menu = Menu::lectern(7, book.clone())?;
        let mut inventory: Inventory = std::array::from_fn(|_| None);
        assert_eq!(menu.slot_count(), 1);
        for (i, row) in sequence.iter().enumerate() {
            assert_eq!(row.source, source);
            let mut sent = Vec::new();
            let old = value.page;
            if i == 0 {
                assert!(row.request.is_empty());
                sent.push(packet(
                    menu::OPEN_SCREEN,
                    menu.open_lectern_packet(registry)?,
                ));
                sent.push(packet(
                    menu::SET_CONTENT,
                    menu.full_sync(&inventory, registry)?,
                ));
                sent.push(packet(
                    menu::SET_DATA,
                    menu.lectern_data_packet(value.page)?,
                ));
                sent.push(packet(
                    menu::SET_SLOT,
                    Menu::inventory().slot_sync(45, &inventory, registry)?,
                ));
            } else {
                let request = bytes(&row.request);
                assert_eq!(u32::from(request[0]), menu::CONTAINER_BUTTON_CLICK);
                let (id, button) = menu::decode_button(&request[1..])?;
                assert_eq!(id, menu.id());
                let accepted = if let Some(target) = button_page(old, button) {
                    value.set_page(target);
                    true
                } else if button == 3 && row.build {
                    assert_eq!(crate::drops::give(&book, &mut inventory, 0, registry)?, 0);
                    value.set_book(None, registry)?;
                    assert!(menu.set_container_slot(0, None)?);
                    sent.push(packet(
                        menu::SET_SLOT,
                        menu.slot_sync(0, &inventory, registry)?,
                    ));
                    true
                } else {
                    false
                };
                assert_eq!(accepted, row.accepted, "case {source} click {i}");
                if old != value.page {
                    sent.push(packet(
                        menu::SET_DATA,
                        menu.lectern_data_packet(value.page)?,
                    ));
                }
            }
            assert_eq!(inventory[0].as_ref(), row.taken.then_some(&book));
            assert_eq!(menu.container()[0], value.book);
            assert_eq!(state(&value), row.after, "case {source} click {i}");
            assert_eq!(
                sent,
                row.sent.iter().map(|p| bytes(p)).collect::<Vec<_>>(),
                "case {source} click {i}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry, JDK 25 and assembled Canvas classes"]
fn lectern_books_pages_signals_and_button_packets_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = Command::new(gradle)
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/lectern/trace.gradle",
            ":canvas-server:rustoliaLecternTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", dir.path().display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let snapshots = storage(dir.path(), &registry)?;
    buttons(dir.path(), &registry, &snapshots)
}
