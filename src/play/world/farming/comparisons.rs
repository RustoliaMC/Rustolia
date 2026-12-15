use super::*;
use crate::random::{LegacyRandomSource, RandomSource};
use std::str::{FromStr, SplitAsciiWhitespace};

pub(in crate::play::world) fn canvas(script: &str, task: &str) -> io::Result<String> {
    let dir = tempfile::tempdir()?;
    let trace = dir.path().join("farming.txt");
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
            script,
            task,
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

pub(super) fn take<T: FromStr>(fields: &mut SplitAsciiWhitespace<'_>) -> T
where
    T::Err: std::fmt::Debug,
{
    fields.next().unwrap().parse().unwrap()
}

pub(super) fn block(
    registry: &RegistrySnapshot,
    fields: &mut SplitAsciiWhitespace<'_>,
) -> BlockState {
    let entry = registry.block_state(take(fields)).unwrap();
    entry
        .pairs()
        .fold(BlockState::new(entry.name.as_str()), |state, (k, v)| {
            state.with_property(k, v)
        })
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn farming_growth_bonemeal_and_moisture_match_canvas() -> io::Result<()> {
    // Run Gradle before entering the owner. Canvas supplies the two layers
    // of each plot, final block states and the next long from each stream.
    let trace = canvas(
        "parity/farming/trace.gradle",
        ":canvas-server:rustoliaFarming",
    )?;
    crops::with_owner(Default::default(), move |patch| {
        let registry = patch.registry;
        let mut rows = trace.lines();
        for _ in 0..210 {
            let line = rows.next().unwrap();
            let mut plot = line.split_ascii_whitespace();
            assert_eq!(plot.next(), Some("plot"));
            let y: i32 = take(&mut plot);
            let pos = [47, y, 47];
            let speed: f32 = take(&mut plot);
            let ticking: bool = take(&mut plot);
            for x in 46..=48 {
                for z in 46..=48 {
                    patch.set([x, y - 1, z], block(registry, &mut plot))?;
                    patch.set([x, y, z], block(registry, &mut plot))?;
                }
            }
            assert_eq!(plot.next(), None);
            let state = patch.block(pos).unwrap();
            assert_eq!(crops::ticks(&state), ticking, "{line}");
            assert_eq!(
                crops::growth_speed(patch, pos, &state),
                Some(speed),
                "{line}"
            );
            for _ in 0..12 {
                let mut fields = rows.next().unwrap().split_ascii_whitespace();
                assert_eq!(fields.next(), Some("draw"));
                let seed = take(&mut fields);
                let mut random = LegacyRandomSource::new(seed);
                patch.set(pos, state.clone())?;
                crops::random_tick(patch, pos, &state, &mut random)?;
                assert_eq!(
                    patch.block(pos),
                    Some(block(registry, &mut fields)),
                    "tick {seed} {line}"
                );
                assert_eq!(
                    random.next_long(),
                    take::<i64>(&mut fields),
                    "tick RNG {seed} {line}"
                );
                patch.set(pos, state.clone())?;
                random.set_seed(seed);
                let consumed = crops::bonemeal(patch, pos, &state, &mut random)?;
                assert_eq!(consumed, take::<bool>(&mut fields), "meal {seed} {line}");
                assert_eq!(
                    patch.block(pos),
                    Some(block(registry, &mut fields)),
                    "meal {seed} {line}"
                );
                assert_eq!(
                    random.next_long(),
                    take::<i64>(&mut fields),
                    "meal RNG {seed} {line}"
                );
                assert_eq!(fields.next(), None);
            }
        }

        // A separate chunk corner exercises both inclusive water layers,
        // out-of-range water, waterlogging and the dry covered-soil case.
        let pos = [31, 63, 31];
        for _ in 0..80 {
            let line = rows.next().unwrap();
            let mut fields = line.split_ascii_whitespace();
            assert_eq!(fields.next(), Some("soil"));
            let state = block(registry, &mut fields);
            patch.set(pos, state.clone())?;
            patch.set([31, 64, 31], block(registry, &mut fields))?;
            let source = pos.map(|n| n + take::<i32>(&mut fields));
            let before = patch.block(source).unwrap();
            patch.set(source, block(registry, &mut fields))?;
            soil::random_tick(patch, pos, &state)?;
            assert_eq!(
                patch.block(pos),
                Some(block(registry, &mut fields)),
                "{line}"
            );
            assert_eq!(fields.next(), None);
            patch.set(source, before)?;
        }
        assert_eq!(rows.next(), None);
        Ok(())
    })
}
