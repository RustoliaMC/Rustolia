use super::{Tag, compound, pretty};
use crate::{Limits, read_file};
use serde::Deserialize;
use std::{fs, io, path::Path, process::Command};

#[test]
fn command_limits_and_unsupported_syntax_fail_cleanly() {
    for input in [
        format!("{{v:{0}1{1}}}", "[".repeat(64), "]".repeat(64)),
        format!("{{v:[{}]}}", "1,".repeat(32768)),
        format!("{{v:'{}'}}", "\0".repeat(32768)),
        " ".repeat(128 * 1024) + "{}",
        "{v:uuid('not-a-uuid')}".into(),
        "{v:'\\N{LATIN CAPITAL LETTER A}'}".into(),
    ] {
        assert!(compound(&input).is_err());
    }
    assert!(pretty(&Tag::End).is_err());
    let c = compound("{v:[B;0xffub,1],other:'\\uD83C\\uDF31'}").unwrap();
    assert_eq!(c.get("v"), Some(&Tag::ByteArray(vec![255, 1])));
    assert_eq!(pretty(c.get("other").unwrap()).unwrap(), "\"🌱\"");
}

#[derive(Deserialize)]
struct Sample {
    input: String,
    pretty: Option<String>,
}

fn compare(root: &Path) -> io::Result<()> {
    let mut accepted = 0;
    let mut rejected = 0;
    for (i, line) in fs::read_to_string(root.join("trace.jsonl"))?
        .lines()
        .enumerate()
    {
        let Sample {
            input,
            pretty: display,
        } = serde_json::from_str(line)?;
        if let Some(display) = display {
            let value = compound(&input).unwrap_or_else(|e| panic!("{input}: {e}"));
            let data = fs::read(root.join(format!("{i}.nbt")))?;
            assert_eq!(
                value,
                read_file(&data, Limits::default()).unwrap(),
                "{input}"
            );
            assert_eq!(pretty(&Tag::Compound(value))?, display, "{input}");
            accepted += 1;
        } else {
            assert!(compound(&input).is_err(), "{input}");
            rejected += 1;
        }
    }
    assert_eq!((accepted, rejected), (12, 24));
    Ok(())
}

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn command_snbt_values_rejections_and_display_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    };
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(workspace.join(gradle))
        .current_dir(&workspace)
        .args([
            "--quiet",
            "--console=plain",
            "--no-configuration-cache",
            "-I",
            "parity/nbt/snbt.gradle",
            ":canvas-server:rustoliaSnbtTrace",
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
