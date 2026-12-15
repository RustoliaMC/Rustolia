//! Replay the Java transfer loop at its synchronous event boundary.
use super::{Endpoint, Hopper, InventoryMoveReply, Item, MoveCandidate, tick_with_events};
use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde::Deserialize;
use std::process::Command;
use std::{fs, io};

type Slots = Vec<(usize, String, u8)>;

fn slots(size: usize, entries: &Slots) -> Vec<Option<Item>> {
    let mut result = vec![None; size];
    for (index, name, count) in entries {
        assert!(
            result[*index]
                .replace(Item::new(name, *count).unwrap())
                .is_none()
        );
    }
    result
}

#[derive(Deserialize)]
struct Event {
    push: bool,
    slot: usize,
    source_type: String,
    destination_type: String,
    source: Slots,
    destination: Slots,
    action: String,
    get: bool,
    set: bool,
}

impl Event {
    fn reply(&self, candidate: MoveCandidate<'_>, name: &str) -> InventoryMoveReply {
        use InventoryMoveReply::*;
        assert_eq!(
            (candidate.push, candidate.slot),
            (self.push, self.slot),
            "{name}"
        );
        assert_eq!(
            self.source_type,
            if candidate.push { "HOPPER" } else { "BARREL" },
            "{name}"
        );
        assert_eq!(
            self.destination_type,
            if !candidate.push || name == "chain" {
                "HOPPER"
            } else {
                "BARREL"
            },
            "{name}"
        );

        // The transfer loop retains the actual count for the eventual debit.
        // Compare its listener view at Paper's temporary transfer amount.
        let mut source = candidate.source.to_vec();
        source[candidate.slot].as_mut().unwrap().count = 1;
        assert_eq!(source, slots(source.len(), &self.source), "{name}");
        assert_eq!(
            candidate.destination,
            slots(candidate.destination.len(), &self.destination),
            "{name}"
        );
        let replacement = || Item::new("emerald", 1).unwrap();
        match (self.action.as_str(), self.get, self.set) {
            ("skip", false, false) => SkipRemaining,
            ("allow", true, false) => Allow,
            ("cancel", false, false) => Cancel,
            ("replace", false, true) => Replace(replacement()),
            ("mirror" | "mirror_cancel", true, false) | ("dual" | "dual_cancel", true, true) => {
                Mirror {
                    source: Item::new("diamond", 1).unwrap(),
                    replacement: self.set.then(replacement),
                    cancelled: self.action.ends_with("_cancel"),
                }
            }
            unexpected => panic!("{name} unexpected listener flags {unexpected:?}"),
        }
    }
}

#[derive(Deserialize)]
struct Tick {
    name: String,
    hopper: Slots,
    source: Slots,
    target: Slots,
    events: Vec<Event>,
    hopper_after: Slots,
    source_after: Slots,
    target_after: Slots,
    cooldown: i32,
    changed: bool,
    receiver: Option<i32>,
}

impl Tick {
    fn compare(&self, registry: &RegistrySnapshot) -> io::Result<()> {
        let name = &self.name;
        let mut hopper = Hopper {
            slots: slots(5, &self.hopper).try_into().unwrap(),
            ..Default::default()
        };
        let mut source = slots(27, &self.source);
        let mut receiver = Hopper::default();
        let mut barrel = slots(27, &self.target);
        let target = if self.receiver.is_some() {
            receiver.slots = slots(5, &self.target).try_into().unwrap();
            Endpoint::Hopper(&mut receiver, false)
        } else {
            Endpoint::Plain(&mut barrel)
        };
        let mut calls = self.events.iter();
        let changed = tick_with_events(
            &mut hopper,
            true,
            5,
            Some(target),
            Some(Endpoint::Plain(&mut source)),
            registry,
            |candidate| {
                calls
                    .next()
                    .unwrap_or_else(|| panic!("{name} extra event"))
                    .reply(candidate, name)
            },
        )?;
        assert!(calls.next().is_none(), "{name} missing event");
        assert_eq!(
            (changed, hopper.cooldown),
            (self.changed, self.cooldown),
            "{name}"
        );
        assert_eq!(
            hopper.slots.as_slice(),
            slots(5, &self.hopper_after),
            "{name}"
        );
        assert_eq!(source, slots(27, &self.source_after), "{name}");
        if let Some(cooldown) = self.receiver {
            assert_eq!(receiver.cooldown, cooldown, "{name}");
            assert_eq!(
                receiver.slots.as_slice(),
                slots(5, &self.target_after),
                "{name}"
            );
        } else {
            assert_eq!(barrel, slots(27, &self.target_after), "{name}");
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
fn canvas_hopper_move_events_retries_and_mirrors_match_java() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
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
        "parity/hopper/moves.gradle",
        ":canvas-server:rustoliaHopperMoves",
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
    let rows = fs::read_to_string(dir.path().join("moves.jsonl"))?;
    let mut calls = 0;
    for line in rows.lines() {
        let tick: Tick = serde_json::from_str(line)?;
        calls += tick.events.len();
        tick.compare(&registry)?;
    }
    assert_eq!((rows.lines().count(), calls), (22, 28));
    Ok(())
}
