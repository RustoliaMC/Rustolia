use rustolia::clocks::{OVERWORLD, THE_END, WorldClocks};
use rustolia::commands::TimeQuery;
use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use std::fmt::Write as _;
use std::fs;
use std::process::Command;

const LAB: &[u8] = b"Rustolia disposable flat world v1\n";

// Include endpoints of VarLong encodings, signed overflow, negative Java
// remainders and period counts outside the signed 32-bit result range.
const CASES: &[(i64, f32, bool, bool, usize)] = &[
    (0, 1., false, true, 0),
    (999, 0.25, false, true, 4),
    (6000, 0.125, false, true, 2),
    (13000, 1., true, true, 286),
    (18000, 0.2, false, false, 113),
    (23_999, 1.125, false, true, 1),
    (47_999, 1.0e-5, false, true, 101_000),
    (191_999, 0.1, false, true, 17),
    (0, 1000., false, true, 1001),
    (127, 0.33, false, true, 2),
    (128, 0.3, false, true, 2),
    (16_383, 0.12345679, false, true, 0),
    (16_384, 0.12345679, false, true, 0),
    (-1, 0.5, false, true, 0),
    (-24_001, 0.5, false, true, 0),
    (i32::MAX as i64, 1., false, true, 0),
    (24_000 * i32::MAX as i64, 1., false, true, 0),
    (24_000 * i32::MAX as i64, 1., false, true, 24_000),
    (i64::MAX, 1., false, true, 0),
    (i64::MAX, 1., false, true, 1),
    (123_456, 0.1, false, true, 2_117),
];

fn append(output: &mut Vec<u8>, clocks: &WorldClocks) {
    let state = clocks.state(OVERWORLD).unwrap();
    output.extend(state.total_ticks.to_be_bytes());
    output.extend(state.partial_tick.to_be_bytes());
    for id in ["day", "moon", "villager_schedule", "early_game"] {
        let time = clocks.timeline(id).unwrap();
        output.extend(time.current_ticks.to_be_bytes());
        output.extend(time.period_count.to_be_bytes());
    }
    for kind in [
        TimeQuery::GameTime,
        TimeQuery::Time,
        TimeQuery::Day,
        TimeQuery::DayRepetition,
    ] {
        output.extend(clocks.query(kind).to_be_bytes());
    }
    let markers = [
        "day",
        "midnight",
        "night",
        "noon",
        "roll_village_siege",
        "wake_up_from_sleep",
    ];
    output.extend((markers.len() as u32).to_be_bytes());
    for key in markers {
        let marker = clocks.marker(OVERWORLD, key).unwrap();
        let full = format!("minecraft:{key}");
        output.extend((full.len() as u16).to_be_bytes());
        output.extend(full.as_bytes());
        output.push(marker.show_in_commands as u8);
        output.push(marker.occurs_at(state.total_ticks) as u8);
        output.extend(marker.repetition_count(state.total_ticks).to_be_bytes());
        output.extend(marker.next_time(state.total_ticks).to_be_bytes());
    }
    for bytes in [
        clocks.full_sync(),
        clocks.clock_sync(OVERWORLD).unwrap(),
        clocks.game_time_sync(),
    ] {
        output.extend((bytes.len() as u32 + 1).to_be_bytes());
        output.push(115);
        output.extend(bytes);
    }
}

#[test]
#[ignore = "requires a vanilla registry snapshot, JDK 25 and ./gradlew applyAllPatches"]
fn canvas_global_clock_ticks_timeline_markers_command_results_packets_and_saved_data() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("rustolia.flat"), LAB).unwrap();
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let mut clocks = WorldClocks::open_disposable(root, &registry).unwrap();
    clocks.set_total_ticks(OVERWORLD, 42422).unwrap();
    clocks.set_rate(OVERWORLD, 2.125).unwrap();
    clocks.set_total_ticks(THE_END, -129).unwrap();
    clocks.set_rate(THE_END, 1.25).unwrap();
    clocks.set_paused(THE_END, true).unwrap();
    clocks.tick();
    clocks.save().unwrap();
    let mut script = String::new();
    let mut offsets = Vec::new();
    let mut expected = Vec::new();
    for &(ticks, rate, paused, advance, steps) in CASES {
        writeln!(&mut script, "{ticks} {rate} {paused} {advance} {steps}").unwrap();
        clocks.set_total_ticks(OVERWORLD, ticks).unwrap();
        clocks.set_rate(OVERWORLD, rate).unwrap();
        clocks.set_paused(OVERWORLD, paused).unwrap();
        clocks.set_advance_time(advance);
        for _ in 0..steps {
            clocks.tick();
        }
        append(&mut expected, &clocks);
        offsets.push(expected.len());
    }
    fs::write(root.join("cases"), &script).unwrap();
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
        "parity/clocks/trace.gradle",
        ":canvas-server:rustoliaClockTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", root.display()))
    .output()
    .expect("start Gradle");
    assert!(
        output.status.success(),
        "Canvas clock trace failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let java = fs::read(root.join("java.trace")).unwrap();
    if let Some(offset) = java.iter().zip(&expected).position(|(a, b)| a != b) {
        let row = offsets.partition_point(|end| *end <= offset);
        panic!(
            "time mismatch on {:?} at trace byte {offset}, Java {} Rust {}",
            CASES[row], java[offset], expected[offset]
        );
    }
    assert_eq!(java.len(), expected.len());
    let java = root.join("java");
    fs::write(java.join("rustolia.flat"), LAB).unwrap();
    let loaded = WorldClocks::open_disposable(java, &registry).unwrap();
    for id in [OVERWORLD, THE_END] {
        assert_eq!(loaded.state(id).unwrap(), clocks.state(id).unwrap());
    }
}
