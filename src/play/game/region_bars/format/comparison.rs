use super::{ram, tps};
use crate::nbt::{Limits, read_network};
use serde::Deserialize;
use std::{fs, io, path::Path, process::Command};

#[test]
fn ram_handles_missing_and_exceeded_limits() {
    assert_eq!(ram("<percent>", 1, 0, 20.).1, 0.);
    assert_eq!(ram("<percent>", 2, 1, 20.).1, 1.);
}

#[derive(Deserialize)]
struct Row {
    raw: String,
    rate: f64,
    tps: f64,
    mspt: f64,
    utilisation: f64,
    players: usize,
    sprinting: bool,
    used: u64,
    max: u64,
    progress: u32,
}

fn compare(root: &Path) -> io::Result<()> {
    let mut count = 0;
    for (i, line) in fs::read_to_string(root.join("bars.jsonl"))?
        .lines()
        .enumerate()
    {
        let row: Row = serde_json::from_str(line)?;
        let (title, progress) = if row.max > 0 {
            ram(&row.raw, row.used, row.max, row.rate)
        } else {
            tps(
                &row.raw,
                row.tps,
                row.mspt,
                row.utilisation,
                row.players,
                row.sprinting,
                row.rate,
            )
        };
        let bytes = fs::read(root.join(format!("{i}.nbt")))?;
        let expected = read_network(&bytes, Limits::default()).unwrap();
        assert_eq!(title, expected, "region bar {i}");
        assert_eq!(progress.to_bits(), row.progress, "progress {i}");
        count += 1;
    }
    assert_eq!(count, 19);
    Ok(())
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn region_bar_components_and_progress_match_canvas() -> io::Result<()> {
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
            "parity/region_bars/format.gradle",
            ":canvas-server:rustoliaRegionBarTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", dir.path().display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    compare(dir.path())
}
