use super::BuiltinDimension;
use std::{fs, io, process::Command};

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn builtin_dimension_metadata_matches_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let trace = dir.path().join("dimensions.txt");
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let status = Command::new(gradle)
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/level/dimensions.gradle",
            ":canvas-server:rustoliaDimensionTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.display()))
        .status()?;
    assert!(status.success(), "Canvas dimension trace failed");

    let text = fs::read_to_string(trace)?;
    let mut rows = text.lines();
    for dimension in [
        BuiltinDimension::Overworld,
        BuiltinDimension::Nether,
        BuiltinDimension::End,
    ] {
        let row = rows.next().expect("missing Canvas dimension");
        let [id, min, count, height, sky, scale, sea]: [&str; 7] = row
            .split_ascii_whitespace()
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let expected = (
            id,
            min.parse::<i32>().unwrap(),
            count.parse::<u16>().unwrap(),
            height.parse::<i32>().unwrap(),
            sky.parse::<bool>().unwrap(),
            scale.parse::<f64>().unwrap(),
            sea.parse::<i32>().unwrap(),
        );
        let actual = (
            dimension.id(),
            dimension.min_section(),
            dimension.sections(),
            dimension.logical_height(),
            dimension.skylight(),
            dimension.coordinate_scale(),
            dimension.sea_level(),
        );
        assert_eq!(actual, expected);
    }
    assert!(rows.next().is_none());
    Ok(())
}
