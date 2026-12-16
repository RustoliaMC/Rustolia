//! Detect drift in every public declaration of the assembled Canvas API JAR.
//! The full list and the last independently verified copy stay under target/.
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

const PINNED: &str = include_str!("../parity/api/snapshot.tsv");

fn digest(data: &str) -> String {
    let mut value = String::with_capacity(64);
    for byte in Sha256::digest(data.as_bytes()) {
        write!(&mut value, "{byte:02x}").unwrap();
    }
    value
}

fn summary(manifest: &str) -> &str {
    manifest.lines().next().unwrap()
}

fn rows(manifest: &str) -> BTreeMap<&str, &str> {
    manifest
        .lines()
        .skip(1)
        .map(|line| line.split_once('\t').unwrap())
        .collect()
}

fn is_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

#[test]
fn pinned_api_counts_are_consistent() {
    let classes = rows(PINNED);
    assert_eq!(classes.len() + 1, PINNED.lines().count());
    let mut totals = [0usize; 3];
    for counts in classes.values() {
        let mut values = counts.split('\t');
        for count in &mut totals {
            *count += values.next().unwrap().parse::<usize>().unwrap();
        }
        assert!(is_digest(values.next().unwrap()));
        assert!(values.next().is_none());
    }
    let (actual, sha) = summary(PINNED).split_once("\tsha256=").unwrap();
    assert!(is_digest(sha));
    let [fields, methods, constructors] = totals;
    assert_eq!(
        actual,
        format!(
            "classes={}\tfields={fields}\tmethods={methods}\tconstructors={constructors}",
            classes.len()
        )
    );
    for name in [
        "org/bukkit/Bukkit",
        "org/bukkit/plugin/java/JavaPlugin",
        "io/papermc/paper/threadedregions/scheduler/GlobalRegionScheduler",
        "io/canvasmc/canvas/region/RegionThreadingTickManager$RegionHandle",
    ] {
        assert!(classes.contains_key(name), "Missing public class {name}");
    }
}

fn changes(pinned: &str, observed: &str, previous: Option<&str>, current: &str) -> String {
    let old = rows(pinned);
    let new = rows(observed);
    let mut diff = format!("- {}\n+ {}\n", summary(pinned), summary(observed));
    for name in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        if old.get(name) == new.get(name) {
            continue;
        }
        if let Some(before) = old.get(name) {
            writeln!(&mut diff, "- {name}\t{before}").unwrap();
        }
        if let Some(after) = new.get(name) {
            writeln!(&mut diff, "+ {name}\t{after}").unwrap();
        }
    }
    if let Some(previous) = previous {
        diff.push_str("\nPublic declarations\n");
        let before = previous.lines().collect::<BTreeSet<_>>();
        let after = current.lines().collect::<BTreeSet<_>>();
        for line in before.difference(&after) {
            writeln!(&mut diff, "- {line}").unwrap();
        }
        for line in after.difference(&before) {
            writeln!(&mut diff, "+ {line}").unwrap();
        }
    } else {
        diff.push_str("\nNo verified prior signatures. See parity/api/README.md to compare a previous API JAR.\n");
    }
    diff
}

#[test]
fn report_distinguishes_an_added_type_a_removed_type_and_a_changed_descriptor() {
    let old = "old\napp/Gone\t0\t0\t0\t1\napp/Keep\t0\t1\t0\t2\n";
    let new = "new\napp/Added\t0\t0\t0\t3\napp/Keep\t0\t1\t0\t4\n";
    let before = "app/Keep\tmethod\tread\t()I\tPUBLIC\n";
    let after = "app/Keep\tmethod\tread\t()J\tPUBLIC\n";
    let report = changes(old, new, Some(before), after);
    assert!(report.contains("- app/Gone") && report.contains("+ app/Added"));
    assert!(report.contains("- app/Keep") && report.contains("+ app/Keep"));
    assert!(report.contains(&format!("- {before}+ {after}")));
    assert!(changes(old, new, None, after).contains("No verified prior signatures"));
}

#[test]
#[ignore = "requires JDK 25 and ./gradlew applyAllPatches"]
fn public_canvas_api_matches_pinned_binary_signatures() {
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
        "parity/api/dump.gradle",
        ":canvas-api:rustoliaApiDump",
    ])
    .output()
    .expect("start Gradle wrapper");
    assert!(
        output.status.success(),
        "Canvas API export failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let dir = Path::new("target/api");
    let current = fs::read_to_string(dir.join("signatures.tsv")).unwrap();
    let observed = fs::read_to_string(dir.join("snapshot.tsv")).unwrap();
    let reference = dir.join("reference.tsv");
    let report = dir.join("changes.txt");
    let sha = digest(&current);
    assert_eq!(
        summary(&observed).split_once("\tsha256=").unwrap().1,
        sha,
        "inconsistent API export"
    );
    if !PINNED.lines().eq(observed.lines()) {
        // On a clean checkout the per-class digests still identify changed
        // owners. A previous passing run additionally enables exact diffs.
        let pinned_sha = summary(PINNED).split_once("\tsha256=").unwrap().1;
        let previous = fs::read_to_string(reference)
            .ok()
            .filter(|s| digest(s) == pinned_sha);
        let diff = changes(PINNED, &observed, previous.as_deref(), &current);
        fs::write(&report, &diff).unwrap();
        panic!(
            "Public API changed. Full report in {}, declarations in target/api/signatures.tsv\n{}",
            report.display(),
            diff.lines().take(32).collect::<Vec<_>>().join("\n")
        );
    }
    fs::write(report, "Public API matches parity/api/snapshot.tsv\n").unwrap();
    fs::write(reference, current).unwrap();
}
