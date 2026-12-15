//! Real PaperLevelOverrides in a copied dimension, followed by a Canvas
//! SavedDataStorage reload of the Rust-written disposable world.
use super::*;
use crate::level::{COPY_MARKER, dimension_path};
use Difficulty::*;

fn canvas(directory: &Path, phase: &str) -> io::Result<()> {
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = std::process::Command::new(gradle)
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/level/difficulty.gradle",
            ":canvas-server:rustoliaDifficultyTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", directory.display()))
        .arg(format!("-PrustoliaPhase={phase}"))
        .output()?;
    let log = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && log.contains(&format!("TRACE difficulty {phase}")),
        "{log}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn difficulty_overrides_reload_in_canvas() -> io::Result<()> {
    let trace = tempfile::tempdir()?;
    canvas(trace.path(), "seed")?;
    let file = "data/paper/level_overrides.dat";
    for (name, initial, locked, request, effective) in [
        ("peaceful", Easy, true, Peaceful, Peaceful),
        ("easy", Peaceful, true, Easy, Easy),
        ("normal", Peaceful, true, Normal, Normal),
        ("hard", Peaceful, true, Hard, Hard),
        ("hardcore", Easy, true, Peaceful, Hard),
        ("metadata", Hard, false, Normal, Normal),
        ("incomplete", Normal, false, Hard, Hard),
        ("native", Normal, false, Peaceful, Peaceful),
    ] {
        let root = trace.path().join(name).join("world");
        let copy = root.join("world");
        let level = copy.join("level.dat");
        let source = dimension_path(&copy, OVERWORLD)?.join(file);
        if name == "native" {
            fs::create_dir_all(&root)?;
            fs::write(
                root.join("rustolia.flat"),
                b"Rustolia disposable flat world v1\n",
            )?;
        } else {
            fs::write(root.join("rustolia.copy"), COPY_MARKER)?;
        }
        let before = |path: &Path| -> io::Result<_> {
            path.try_exists()?.then(|| fs::read(path)).transpose()
        };
        let original = (before(&level)?, before(&source)?);
        if let Some(bytes) = &original.1 {
            assert_eq!(bytes.starts_with(&[0x1f, 0x8b]), name != "easy");
        }
        let live = SavedDifficulty::open_disposable(&root, (Normal, false), false)?;
        assert_eq!(live.get(), (initial, locked), "{name}");
        assert_eq!(live.template.hardcore, name == "hardcore", "{name}");
        live.save()?;
        assert!(!root.join(file).try_exists()?);
        live.set(request);
        live.save()?;
        let reopened = SavedDifficulty::open_disposable(&root, (Easy, !locked), true)?;
        assert_eq!(reopened.get(), (effective, locked), "{name}");
        assert_eq!(reopened.template.hardcore, name == "hardcore", "{name}");
        assert_eq!((before(&level)?, before(&source)?), original, "{name}");
    }
    canvas(trace.path(), "verify")
}
