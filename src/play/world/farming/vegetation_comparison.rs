use super::comparisons::{block, canvas, take};
use super::*;
use crate::play::PlaySettings;
use crate::random::{LegacyRandomSource, RandomSource};

fn replay(patch: &mut Patch<'_>, trace: &str) -> io::Result<()> {
    let registry = patch.registry;
    let mut counts = [0; 3];
    // The underground plot is a sealed air pocket. Above ground the same
    // columns span four loaded chunks, clear of the flat terrain.
    for x in 46..=48 {
        for z in 46..=48 {
            for y in 37..=42 {
                patch.set([x, y, z], BlockState::new("minecraft:air"))?;
            }
        }
    }
    for line in trace.lines() {
        let mut fields = line.split_ascii_whitespace();
        match fields.next().unwrap() {
            "snow" => {
                counts[0] += 1;
                let pos = [47, 68, 47];
                let state = block(registry, &mut fields);
                assert_eq!(grass::ticks(&state), take::<bool>(&mut fields), "{line}");
                patch.set(pos, state.clone())?;
                patch.set(offset(pos, 1), block(registry, &mut fields))?;
                grass::update_shape(patch, pos, &state)?;
                assert_eq!(
                    patch.block(pos),
                    Some(block(registry, &mut fields)),
                    "{line}"
                );
            }
            "spread" => {
                counts[1] += 1;
                let pos = [47, take(&mut fields), 47];
                let mut random = LegacyRandomSource::new(take(&mut fields));
                let mut plot = [[0; 3]; 9];
                for (i, at) in plot.iter_mut().enumerate() {
                    *at = [46 + i as i32 / 3, take(&mut fields), 46 + i as i32 % 3];
                    patch.set(*at, block(registry, &mut fields))?;
                    patch.set(offset(*at, 1), block(registry, &mut fields))?;
                }
                let state = patch.block(pos).unwrap();
                grass::random_tick(patch, pos, &state, &mut random)?;
                for at in plot {
                    assert_eq!(
                        patch.block(at),
                        Some(block(registry, &mut fields)),
                        "{at:?} {line}"
                    );
                }
                assert_eq!(random.next_long(), take::<i64>(&mut fields), "{line}");
            }
            "leaf" => {
                counts[2] += 1;
                let pos = [47, 74, 47];
                let state = block(registry, &mut fields);
                assert!(leaves::is_leaf(&state), "{line}");
                patch.set(pos, state.clone())?;
                for face in 0..6 {
                    let neighbor = block(registry, &mut fields);
                    assert_eq!(
                        leaves::schedules(&state, &neighbor),
                        take::<bool>(&mut fields),
                        "{face} {line}"
                    );
                    patch.set(offset(pos, face), neighbor)?;
                }
                leaves::update_distance(patch, pos, &state)?;
                assert_eq!(
                    patch.block(pos),
                    Some(block(registry, &mut fields)),
                    "distance {line}"
                );

                // Decay and placement are independent of the distance tick.
                patch.set(pos, state.clone())?;
                assert_eq!(leaves::ticks(&state), take::<bool>(&mut fields), "{line}");
                leaves::random_tick(patch, pos, &state)?;
                assert_eq!(
                    patch.block(pos),
                    Some(block(registry, &mut fields)),
                    "decay {line}"
                );
                patch.set(pos, block(registry, &mut fields))?;
                let default = block(registry, &mut fields);
                assert_eq!(
                    leaves::placement(patch, pos, &default),
                    Some(block(registry, &mut fields)),
                    "placement {line}"
                );
            }
            _ => panic!("unexpected row {line}"),
        }
        assert_eq!(fields.next(), None, "{line}");
    }
    assert_eq!(counts, [78, 208, 392]);
    Ok(())
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn vegetation_spread_snow_and_leaf_updates_match_canvas() -> io::Result<()> {
    let trace = canvas(
        "parity/farming/vegetation.gradle",
        ":canvas-server:rustoliaVegetation",
    )?;
    let (normal, disabled) = trace
        .strip_prefix("settings false\n")
        .unwrap()
        .split_once("settings true\n")
        .unwrap();
    for (off, rows) in [(false, normal), (true, disabled)] {
        let settings = PlaySettings {
            disable_grass_light_checks: off,
            farming: crate::config::Farming {
                disable_leaf_decay: off,
                ..Default::default()
            },
            ..Default::default()
        };
        let rows = rows.to_owned();
        crops::with_owner(settings, move |patch| replay(patch, &rows))?;
    }
    Ok(())
}
