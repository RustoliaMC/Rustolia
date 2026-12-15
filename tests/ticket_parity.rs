//! Run ./gradlew applyAllPatches first, then cargo test --test ticket_parity -- --ignored.

use rustolia::region::ChunkPos;
use rustolia::ticket::{TicketManager, UNLOADED, full_status, generation_status};
use std::fs;
use std::path::Path;
use std::process::Command;

fn snapshot(manager: &TicketManager) -> String {
    let mut levels: Vec<_> = manager
        .levels()
        .map(|(pos, level)| (pos.packed(), level))
        .collect();
    levels.sort_unstable();
    let entries: Vec<_> = levels
        .into_iter()
        .map(|(key, level)| format!("{key}={level}"))
        .collect();
    format!("{{{}}}", entries.join(", "))
}

enum Step {
    Add(ChunkPos, u64, u8, u64),
    Remove(ChunkPos, u64, u8),
    Release(ChunkPos, u64, u8),
    Tick(ChunkPos),
    Apply,
}

impl Step {
    fn run(self, manager: &mut TicketManager) -> (String, String) {
        match self {
            Self::Add(pos, id, level, ticks) => (
                format!("add {} {} {id} {level} {ticks}", pos.x, pos.z),
                manager.add(pos, id, level, ticks).to_string(),
            ),
            Self::Remove(pos, id, level) => (
                format!("remove {} {} {id} {level}", pos.x, pos.z),
                manager.remove(pos, id, level).to_string(),
            ),
            Self::Release(pos, id, level) => (
                format!("release {} {} {id} {level}", pos.x, pos.z),
                manager.remove_immediate(pos, id, level).to_string(),
            ),
            Self::Tick(pos) => (
                format!("tick {} {}", pos.x, pos.z),
                manager.tick_where(|p| p == pos).to_string(),
            ),
            Self::Apply => {
                manager.apply();
                ("apply".to_owned(), snapshot(manager))
            }
        }
    }
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn ticket_levels_and_statuses_match_canvas() {
    use Step::*;
    let a = ChunkPos::new(-65, 63);
    let b = ChunkPos::new(-64, 64);
    let c = ChunkPos::new(-52, 71);
    let far = ChunkPos::new(0, -1);
    let mut manager = TicketManager::default();
    let mut expected = Vec::new();
    for level in 0..=UNLOADED {
        let full = format!("{:?}", full_status(level)).to_ascii_lowercase();
        let generation = generation_status(level).map_or_else(
            || "none".to_owned(),
            |s| format!("{s:?}").to_ascii_lowercase(),
        );
        expected.push(format!("{level} {full} {generation}"));
    }
    let mut trace = String::new();
    for step in [
        // Overlapping sources on different Moonrise sections. A separate source
        // crosses zero, with a timed ticket masked by a stronger permanent one.
        Add(a, 1, 33, 0),
        Add(b, 2, 36, 0),
        Add(c, 3, 32, 2),
        Add(far, 1, 44, 1),
        Add(far, 1, 41, 0),
        Add(far, 1, 45, 0),
        Apply,
        Tick(c),
        Tick(far),
        Add(c, 3, 32, 2),
        Tick(c),
        Apply,
        // Removing one of two equal strongest tickets has no grace period.
        Add(a, 4, 33, 0),
        Remove(a, 1, 33),
        Remove(a, 1, 33),
        Tick(a),
        Apply,
        Remove(a, 4, 33),
        Apply,
        Tick(a),
        Apply,
        Tick(c),
        Apply,
        // Several edits to one source before draining the propagator.
        Add(b, 2, 31, 0),
        Add(c, 5, 35, 0),
        Release(c, 5, 35),
        Apply,
        Release(b, 2, 31),
        Add(b, 2, 31, 0),
        Apply,
        Release(b, 2, 31),
        Add(b, 2, 35, 1),
        Apply,
        Tick(b),
        Apply,
        Release(b, 2, 36),
        Remove(far, 1, 41),
        Apply,
        Tick(far),
        Apply,
        Apply,
        // Widest supported propagation and exact unloaded boundary.
        Add(far, 1, 0, 1),
        Apply,
        Tick(far),
        Apply,
    ] {
        let (command, result) = step.run(&mut manager);
        trace.push_str(&command);
        trace.push('\n');
        expected.push(result);
    }
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("tickets.txt");
    fs::write(&file, &trace).unwrap();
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
        "parity/tickets/trace.gradle",
        ":canvas-server:rustoliaTicketTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", file.display()))
    .output()
    .expect("start Gradle wrapper");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Canvas driver failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: Vec<_> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("TRACE "))
        .collect();
    assert_eq!(
        actual.len(),
        expected.len(),
        "one result per level and step"
    );
    for (i, (rust, java)) in expected.iter().zip(actual).enumerate() {
        if rust == java {
            continue;
        }
        // Show only the first differing position even for thousands of holders.
        let mut rust = rust.split(", ");
        let mut java = java.split(", ");
        loop {
            let pair = (rust.next(), java.next());
            assert_eq!(pair.0, pair.1, "output {} in {}", i + 1, file.display());
            if pair.0.is_none() {
                break;
            }
        }
    }
}
