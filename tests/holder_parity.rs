//! Run ./gradlew applyAllPatches first, then cargo test --test holder_parity -- --ignored.

use rustolia::holder::{ChunkStatus, HolderManager, status_for_mask};
use rustolia::region::{ChunkPos, Regionizer};
use rustolia::scheduler::ChunkTarget;
use rustolia::ticket::{MAX_TICKET_LEVEL, TicketManager};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn generation_readiness_and_unload_order_match_canvas() {
    let mut expected = Vec::new();
    for loading in [false, true] {
        for status in ChunkStatus::ALL {
            let mut row = format!("{status:?} {}", ChunkTarget::Generation(status).level());
            for radius in 0..=status.radius(loading) {
                write!(row, " {:?}", status.requirement(radius, loading).unwrap()).unwrap();
            }
            assert!(
                status
                    .requirement(status.radius(loading) + 1, loading)
                    .is_none()
            );
            expected.push(row.to_ascii_lowercase());
        }
    }

    let mut trace = String::new();
    // Remove one position at a time from both neighbourhoods to exercise
    // every bit in the full-status rule, including the center.
    for mask in [0, 1 << 12, (7 << 6) | (7 << 11) | (7 << 16), (1 << 25) - 1] {
        for sample in std::iter::once(mask).chain((0..25).map(|bit| mask ^ (1 << bit))) {
            writeln!(trace, "mask {sample}").unwrap();
            expected.push(format!("{:?}", status_for_mask(sample)).to_ascii_lowercase());
        }
    }

    // Interleave sections, revive a subset and put one empty section at the
    // back of the queue. Compare every position in actual retirement order.
    let mut holders = HolderManager::for_world(&Regionizer::new(4));
    let mut tickets = TicketManager::default();
    let mut pending = BTreeSet::new();
    for (x, z) in [
        (-32, 3),
        (55, 50),
        (0, 0),
        (-31, 1),
        (1, 1),
        (55, 50),
        (20, -12),
        (-32, 3),
        (55, 50),
        (-30, 4),
        (1, 1),
        (3, 2),
    ] {
        let pos = ChunkPos::new(x, z);
        tickets.add(pos, 1, MAX_TICKET_LEVEL, 0);
        holders.apply(&tickets.apply());
        if pending.remove(&pos) {
            writeln!(trace, "revive {x} {z}").unwrap();
        } else {
            pending.insert(pos);
            tickets.remove_immediate(pos, 1, MAX_TICKET_LEVEL);
            holders.apply(&tickets.apply());
            writeln!(trace, "queue {x} {z}").unwrap();
        }
    }
    expected.extend(
        holders
            .unload_where(usize::MAX, |_| true)
            .into_iter()
            .map(|p| p.packed().to_string()),
    );

    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("holders.txt");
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
        "parity/holders/trace.gradle",
        ":canvas-server:rustoliaHolderTrace",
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
        "one result per stage, mask and retired position"
    );
    for (i, (rust, java)) in expected.iter().zip(actual).enumerate() {
        assert_eq!(rust, java, "output row {} in {}", i + 1, file.display());
    }
}
