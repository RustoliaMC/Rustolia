use super::*;
use crate::level::saved::read_saved;
use crate::stopwatches::Stopwatch;
use std::fs;

#[test]
#[ignore = "requires JDK 25 and assembled Canvas classes"]
fn stopwatch_commands_elapsed_and_checkpoints_match_canvas() -> io::Result<()> {
    let trace = tempfile::tempdir()?;
    let gradle = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    let status = std::process::Command::new(gradle)
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/commands/stopwatch.gradle",
            ":canvas-server:rustoliaStopwatchTrace",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.path().display()))
        .status()?;
    assert!(status.success());
    let world = tempfile::tempdir()?;
    let dir = world.path();
    fs::write(
        dir.join("rustolia.flat"),
        b"Rustolia disposable flat world v1\n",
    )?;
    let mut watches = Stopwatches::open_disposable(dir, 1000)?;
    let mut counts = [0; 4];
    for row in fs::read_to_string(trace.path().join("stopwatch.txt"))?.lines() {
        let fields = row.split_ascii_whitespace().collect::<Vec<_>>();
        let long = |index: usize| fields[index].parse::<i64>().unwrap();
        let float = |index: usize| fields[index].parse::<f64>().unwrap();
        match fields[0] {
            "cmd" => {
                counts[0] += 1;
                let now = long(1);
                let id = fields[3];
                let action = match fields[2] {
                    "create" => StopwatchCommand::Create(id.into()),
                    "query" => StopwatchCommand::Query(id.into(), float(4)),
                    "restart" => StopwatchCommand::Restart(id.into()),
                    "remove" => StopwatchCommand::Remove(id.into()),
                    _ => panic!("{row}"),
                };
                let (reply, result) = execute(&mut watches, now, &action);
                let status = match reply.outcome {
                    Outcome::Exists => "exists",
                    Outcome::Missing => "missing",
                    _ => "ok",
                };
                assert_eq!(status, fields[5], "{row}");
                let elapsed = watches.elapsed_ms(id, now);
                assert_eq!(elapsed, fields[6].parse().ok(), "{row}");
                assert_eq!(
                    elapsed.map(|ms| query(ms, 1.0).0.to_bits()),
                    fields[7].parse().ok(),
                    "{row}"
                );
                assert_eq!(result, fields[8].parse().ok(), "{row}");
                assert_eq!(fields[9], "1", "{row}");
                assert_eq!(
                    watches.snapshot(now).is_some(),
                    fields[10] == "true",
                    "{row}"
                );
            }
            "save" | "load" => {
                let now = long(1);
                let checkpoint = trace.path().join(fields[2]);
                if fields[0] == "save" {
                    counts[1] += 1;
                    let snapshot = watches.snapshot(now).unwrap();
                    snapshot.save()?;
                    watches.saved(&snapshot);
                    assert_eq!(
                        read_saved(dir, "stopwatches.dat")?,
                        read_saved(&checkpoint, "stopwatches.dat")?,
                        "{row}"
                    );
                } else {
                    // Resume from Java's file at a different monotonic origin.
                    counts[2] += 1;
                    let file = "data/minecraft/stopwatches.dat";
                    fs::copy(checkpoint.join(file), dir.join(file))?;
                    watches = Stopwatches::open_disposable(dir, now)?;
                }
                assert_eq!(
                    watches.snapshot(now).is_some(),
                    fields[3] == "true",
                    "{row}"
                );
                assert_eq!(watches.ids().len() as i64, long(4), "{row}");
                let (entries, remainder) = fields[5..].as_chunks::<2>();
                assert!(remainder.is_empty(), "{row}");
                assert_eq!(entries.len() as i64, long(4), "{row}");
                for pair in entries {
                    assert_eq!(
                        watches.elapsed_ms(pair[0], now),
                        Some(pair[1].parse().unwrap()),
                        "{row}"
                    );
                }
            }
            "elapsed" => {
                counts[3] += 1;
                let elapsed = Stopwatch {
                    creation_ms: long(1),
                    accumulated_ms: long(2),
                }
                .elapsed_ms(long(3));
                let (seconds, result) = query(elapsed, float(4));
                assert_eq!(elapsed, long(5), "{row}");
                assert_eq!(
                    seconds.to_bits(),
                    fields[6].parse::<u64>().unwrap(),
                    "{row}"
                );
                assert_eq!(i64::from(result), long(7), "{row}");
            }
            _ => panic!("{row}"),
        }
    }
    assert_eq!(counts, [21, 3, 3, 8]);
    Ok(())
}
