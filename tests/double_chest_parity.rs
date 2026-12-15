use rustolia::chunk::{BlockState, ChestPair};
use std::process::Command;

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn canvas_double_chest_placement_neighbor_changes_and_slot_order() {
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("positions");
    let status = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--no-configuration-cache",
        "-I",
        "parity/double_chest/trace.gradle",
        ":canvas-server:rustoliaChestPairTrace",
    ])
    .arg(format!("-PrustoliaTrace={}", trace.display()))
    .status()
    .unwrap();
    assert!(status.success());
    let data = std::fs::read_to_string(trace).unwrap();
    let pos = [-1, 65, 511];
    let mut pairs = 0;
    for line in data.lines() {
        let f: Vec<_> = line.split_whitespace().collect();
        let heading = f[0].parse::<f32>().unwrap() * 90.;
        let face = std::array::from_fn(|i| f[1 + i].parse().unwrap());
        let pattern = f[6].parse::<usize>().unwrap();
        let neighbor = |p: [i32; 3]| {
            let dir = [[0, -1], [1, 0], [0, 1], [-1, 0]][pattern / 4 % 4];
            if pattern < 20 && [p[0] - pos[0], p[2] - pos[2]] != dir {
                return Some(BlockState::new("minecraft:air"));
            }
            let kind = if (16..20).contains(&pattern) {
                "right"
            } else {
                "single"
            };
            Some(
                BlockState::new("minecraft:chest")
                    .with_property("facing", ["north", "east", "south", "west"][pattern % 4])
                    .with_property("type", kind),
            )
        };
        let state =
            ChestPair::placement(pos, heading, face, f[4] == "true", f[5] == "true", neighbor);
        for (name, expected) in ["facing", "type", "waterlogged"].into_iter().zip(&f[7..10]) {
            assert_eq!(*state.property(name).unwrap(), *expected, "{line}");
        }
        let Some(pair) = ChestPair::from_half(pos, &state) else {
            assert_eq!(f.len(), 10, "{line}");
            continue;
        };
        pairs += 1;
        let other = pair.partner(pos).unwrap();
        assert_eq!(
            other,
            [f[12].parse().unwrap(), 65, f[13].parse().unwrap()],
            "{line}"
        );
        let joined = pair
            .update_partner(other, &neighbor(other).unwrap(), true)
            .unwrap();
        assert_eq!(*joined.property("type").unwrap(), f[14]);
        let from_other = ChestPair::from_half(other, &joined).unwrap();
        assert_eq!(pair, from_other);
        for (half, expected) in [(pair, f[10]), (from_other, f[11])] {
            let first = if half.positions()[0] == pos {
                "11"
            } else {
                "17"
            };
            assert_eq!(first, expected, "{line}");
        }
        let split = pair.update_partner(other, &joined, false).unwrap();
        assert_eq!(*split.property("type").unwrap(), f[15]);
    }
    assert_eq!((data.lines().count(), pairs), (2304, 272));
}
