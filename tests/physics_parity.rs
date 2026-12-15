use rustolia::physics::{collide, step_heights};
use rustolia::registry::CollisionBox;
use std::process::Command;

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn moonrise_bounding_boxes_and_entity_step_candidates_match() {
    let result = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--console=plain",
        "--no-configuration-cache",
        "-I",
        "parity/physics/trace.gradle",
        ":canvas-server:rustoliaCollisionTrace",
    ])
    .output()
    .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let text = String::from_utf8(result.stdout).unwrap();
    let mut count = 0;
    for line in text.lines().filter_map(|s| s.strip_prefix("TRACE ")) {
        let mut fields = line
            .split_whitespace()
            .map(|s| f64::from_bits(u64::from_str_radix(s, 16).unwrap()));
        let mut vector = || std::array::from_fn(|_| fields.next().unwrap());
        let mut bounds = || CollisionBox {
            min: vector(),
            max: vector(),
        };
        let body = bounds();
        let others: [_; 8] = std::array::from_fn(|_| bounds());
        let requested = vector();
        let expected = vector();
        let result = collide(body, requested, &others);
        assert_eq!(
            result.map(f64::to_bits),
            expected.map(f64::to_bits),
            "case {count}"
        );
        let steps = step_heights(body, &others, 0.6, expected[1] as f32);
        assert_eq!(
            steps,
            fields.map(|v| v as f32).collect::<Vec<_>>(),
            "case {count}"
        );
        count += 1;
    }
    assert_eq!(count, 1024);
}
