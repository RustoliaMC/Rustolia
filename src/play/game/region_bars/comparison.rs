use super::*;
use crate::chat::{Style, TextEnvironment};
use crate::nbt::{Limits, read_network};
use crate::tick::TickRate;
use serde::Deserialize;
use std::ops::ControlFlow;
use std::{fs, io, path::Path, process::Command};

#[test]
fn ram_handles_missing_and_exceeded_limits() {
    let mut ram = RegionizedRamBar::new(0);
    for (max_bytes, progress) in [(0, 0.0), (1, 1.0)] {
        let reading = RamSample {
            used_bytes: 2,
            max_bytes,
            rate: TickRate::default(),
        };
        assert_eq!(ram.build_component(Some("<percent>"), reading).1, progress);
    }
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

fn styled_letters(component: &Component) -> Vec<(char, Style)> {
    let mut result = Vec::new();
    let _: ControlFlow<()> = component.visit_styled(
        &TextEnvironment::default(),
        &Style::EMPTY,
        &mut |style, text| {
            result.extend(text.chars().map(|letter| (letter, style.clone())));
            ControlFlow::Continue(())
        },
    );
    result
}

fn compare(root: &Path) -> io::Result<()> {
    let mut count = 0;
    let mut tps = RegionizedTpsBar::new(0);
    let mut ram = RegionizedRamBar::new(0);
    for (i, line) in fs::read_to_string(root.join("bars.jsonl"))?
        .lines()
        .enumerate()
    {
        let row: Row = serde_json::from_str(line)?;
        let rate = TickRate::new(row.rate as f32).unwrap();
        let (title, progress) = if row.max > 0 {
            ram.build_component(
                Some(&row.raw),
                RamSample {
                    used_bytes: row.used.try_into().unwrap(),
                    max_bytes: row.max.try_into().unwrap(),
                    rate,
                },
            )
        } else {
            tps.build_component(
                Some(&row.raw),
                TpsSample {
                    tps: row.tps,
                    average_tick_ns: row.mspt * 1e6,
                    utilisation: row.utilisation,
                    players: row.players.try_into().unwrap(),
                    sprinting: row.sprinting,
                    rate,
                },
            )
        };
        let bytes = fs::read(root.join(format!("{i}.nbt")))?;
        let expected = read_network(&bytes, Limits::default()).unwrap();
        let expected = ComponentSerialization::from_nbt(&expected).unwrap();
        assert_eq!(
            styled_letters(&title),
            styled_letters(&expected),
            "region bar {i}"
        );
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
