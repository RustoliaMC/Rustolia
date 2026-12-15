use super::*;
use crate::nbt::Tag;

fn canvas() -> io::Result<String> {
    let dir = tempfile::tempdir()?;
    let trace = dir.path().join("conversion.txt");
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let output = std::process::Command::new(gradle)
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/animals/conversion.gradle",
            ":canvas-server:rustoliaConversionTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.display()))
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(trace)
}

#[test]
#[ignore = "requires the pinned server and JDK 25"]
fn canvas_skeleton_and_husk_conversion_tracker_save_load_and_veto() -> io::Result<()> {
    let rows = canvas()?;
    let mut rows = rows.lines();
    for (kind, count) in [(Kind::Skeleton, 448), (Kind::Husk, 908)] {
        let spec = kind.conversion().unwrap();
        let [field, serializer] = spec.metadata;
        assert_eq!(
            rows.next().unwrap(),
            format!("metadata {field} {serializer}")
        );
        let mut mob = Mob::new(1, kind, EntityPose::default(), false)?;
        let mut steps = 0;
        for row in rows.by_ref().take(count) {
            let mut inputs = row.split_ascii_whitespace();
            let op = inputs.next().unwrap();
            let contact = inputs.next().unwrap().parse::<bool>().unwrap();
            let attempt = match op {
                "load" => {
                    mob = Mob::load(2, &mob.save())?;
                    false
                }
                "tick" => {
                    if kind == Kind::Husk {
                        mob.brain.eyes_in_water = contact;
                    } else {
                        mob.brain.in_powder_snow = contact;
                    }
                    mob.conversion_due()
                }
                _ => panic!("{row}"),
            };
            let save = mob.save();
            let number = |key| match save.get(key) {
                Some(&Tag::Int(n)) => n,
                _ => panic!("missing {key}"),
            };
            let expected = format!(
                "{op} {} {attempt} {} {} {} {}",
                mob.afflicted(),
                mob.conversion_time.is_some(),
                mob.affliction_time,
                number(spec.affliction_tag),
                number(spec.countdown_tag)
            );
            assert_eq!(row, expected, "step {steps}");
            steps += 1;
        }
        assert_eq!(steps, count);
    }
    assert!(rows.next().is_none());
    Ok(())
}
