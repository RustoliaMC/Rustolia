use rustolia::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use rustolia::targeting::{Targeting, VANILLA_TARGETS};
use std::{collections::HashMap, process::Command};

fn gradle(script: &str, task: &str, props: &[String]) {
    let output = Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args(["--quiet", "--no-configuration-cache", "-I", script, task])
    .args(props)
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "requires generated Canvas classes and JDK 25"]
fn canvas_outline_and_source_rays_match_loaded_block_getter() {
    if RegistrySnapshot::needs_export(VANILLA_SNAPSHOT).unwrap() {
        gradle(
            "parity/registry/dump.gradle",
            ":canvas-server:rustoliaRegistryDump",
            &[],
        );
    }
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("rays.txt");
    gradle(
        "parity/targeting/trace.gradle",
        ":canvas-server:rustoliaTargetDump",
        &[format!("-PrustoliaTargetTrace={}", file.display())],
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT).unwrap();
    let data = Targeting::load(VANILLA_TARGETS, &registry).unwrap();
    let mut blocks = HashMap::new();
    let mut count = 0;
    let mut hits = 0;
    let mut colliders = 0;
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let cols: Vec<_> = line.split_ascii_whitespace().collect();
        let pos =
            |i: usize| std::array::from_fn::<_, 3, _>(|j| cols[i + j].parse::<i32>().unwrap());
        let vec =
            |i: usize| std::array::from_fn::<_, 3, _>(|j| cols[i + j].parse::<f64>().unwrap());
        if cols[0] == "b" {
            blocks.insert(pos(1), cols[4].parse::<u32>().unwrap());
            continue;
        }
        if cols[0] == "c" {
            let clear = rustolia::targeting::clear_path(&registry, vec(1), vec(4), |p| {
                Some(*blocks.get(&p).unwrap_or(&0))
            });
            assert_eq!(clear, Some(cols[7] == "true"), "{line}");
            colliders += 1;
            continue;
        }
        let actual = data.cast(
            vec(1),
            [cols[4].parse().unwrap(), cols[5].parse().unwrap()],
            cols[6].parse().unwrap(),
            cols[7] == "true",
            |p| Some(*blocks.get(&p).unwrap_or(&0)),
        );
        count += 1;
        if cols[8] == "-" {
            assert_eq!(actual, None, "{line}");
            continue;
        }
        let hit = actual.unwrap_or_else(|| panic!("missed {line}"));
        assert_eq!(hit.pos, pos(8), "{line}");
        assert_eq!(hit.face, cols[11].parse::<u32>().unwrap(), "{line}");
        assert_eq!(hit.inside, cols[12] == "true", "{line}");
        assert_eq!(hit.state, blocks[&hit.pos]);
        for (a, b) in hit.location.into_iter().zip(vec(13)) {
            assert!((a - b).abs() <= 1e-12, "{hit:?} vs {line}");
        }
        hits += 1;
    }
    assert_eq!(count, 8192);
    assert_eq!(colliders, 8192);
    assert!(hits > 3000);
    let mut bytes = std::fs::read(VANILLA_TARGETS).unwrap();
    for n in [0, 10, 20, 100, bytes.len() - 1] {
        assert!(Targeting::from_bytes(&bytes[..n], &registry).is_err());
    }
    bytes[70] ^= 32;
    assert!(Targeting::from_bytes(&bytes, &registry).is_err());
}
