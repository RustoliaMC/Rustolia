use super::comparisons::{block, canvas, take};
use super::*;
use crate::play::PlaySettings;
use std::str::SplitAsciiWhitespace;

const TOP: Pos = [47, 68, 47];

fn placement(
    patch: &mut Patch<'_>,
    fields: &mut SplitAsciiWhitespace<'_>,
    line: &str,
) -> io::Result<()> {
    let registry = patch.registry;
    let face = take(fields);
    let adjacent = offset(TOP, face);
    let clicked = block(registry, fields);
    let other = block(registry, fields);
    patch.set(offset(TOP, 0), BlockState::new("minecraft:stone"))?;
    patch.set([48, 67, 47], BlockState::new("minecraft:stone"))?;
    patch.set(TOP, clicked.clone())?;
    patch.set(adjacent, other.clone())?;
    let target = match take::<i32>(fields) {
        -1 => None,
        0 => Some(TOP),
        1 => Some(adjacent),
        _ => panic!("bad placement {line}"),
    };
    let result = block(registry, fields);
    assert_eq!(snow::plant(patch, TOP, &clicked, face)?, target, "{line}");
    for (at, before) in [(TOP, clicked), (adjacent, other)] {
        let expected = if target == Some(at) { &result } else { &before };
        assert_eq!(patch.block(at).as_ref(), Some(expected), "{line}");
    }
    Ok(())
}

// Generate the specified block light with an actual source. Direct sky
// remains available and must not cause any of the melt or frost decisions.
fn illuminate(patch: &mut Patch<'_>, pos: Pos, light: u8) -> io::Result<Option<Pos>> {
    if light == 0 {
        return Ok(None);
    }
    let lamp = [pos[0] + 15 - i32::from(light), pos[1], pos[2]];
    patch.set(lamp, BlockState::new("minecraft:glowstone"))?;
    assert_eq!(
        patch.light.sample(&patch.terrain, patch.registry, pos)?.1,
        light,
        "{pos:?}"
    );
    Ok(Some(lamp))
}

fn column(
    patch: &mut Patch<'_>,
    fields: &mut SplitAsciiWhitespace<'_>,
    line: &str,
) -> io::Result<()> {
    let registry = patch.registry;
    let cold = take::<bool>(fields);
    let raining = take::<bool>(fields);
    let cap = take::<i32>(fields);
    let light = take::<u8>(fields);
    let below = offset(TOP, 0);
    // The biome zoom at this corner can read any of eight noise cells.
    let biome = if cold {
        "minecraft:snowy_plains"
    } else {
        "minecraft:plains"
    };
    for x in [44, 48] {
        for z in [44, 48] {
            let data = Arc::make_mut(patch.terrain.get_mut(&cell([x, 68, z])).unwrap());
            for y in [64, 68] {
                data.set_biome(x, y, z, biome).map_err(io::Error::other)?;
            }
        }
    }
    patch.set(TOP, block(registry, fields))?;
    patch.set(offset(TOP, 1), BlockState::new("minecraft:air"))?;
    patch.set(offset(TOP, 5), BlockState::new("minecraft:air"))?;
    patch.set(below, block(registry, fields))?;
    let neighbors = take::<usize>(fields);
    for side in 0..4 {
        let state = if side < neighbors {
            BlockState::new("minecraft:water").with_property("level", "0")
        } else {
            BlockState::new("minecraft:air")
        };
        patch.set(offset(below, side + 2), state)?;
    }
    let lamp = illuminate(patch, if raining { TOP } else { below }, light)?;
    if cap == 1 {
        frost::precipitation(patch, TOP, raining)?;
    } else {
        frost::precipitation_with_height(patch, TOP, raining, cap)?;
    }
    assert_eq!(patch.block(TOP), Some(block(registry, fields)), "{line}");
    assert_eq!(patch.block(below), Some(block(registry, fields)), "{line}");
    if let Some(lamp) = lamp {
        patch.set(lamp, BlockState::new("minecraft:air"))?;
    }
    Ok(())
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas classes and the vanilla registry snapshot"]
fn snow_placement_melt_and_ice_formation_match_canvas() -> io::Result<()> {
    let trace = canvas("parity/farming/snow.gradle", ":canvas-server:rustoliaSnow")?;
    for disabled in [false, true] {
        let settings = PlaySettings {
            disable_snow_light_checks: disabled,
            ..Default::default()
        };
        let trace = trace.clone();
        crops::with_owner(settings, move |patch| {
            let registry = patch.registry;
            let mut counts = [0; 4];
            for line in trace.lines() {
                let mut fields = line.split_ascii_whitespace();
                match fields.next().unwrap() {
                    "melt" => {
                        if take::<bool>(&mut fields) != disabled {
                            continue;
                        }
                        counts[0] += 1;
                        let pos = [47, 92, 47];
                        let state = block(registry, &mut fields);
                        patch.set(pos, state.clone())?;
                        let lamp = illuminate(patch, pos, take(&mut fields))?;
                        if *state.name() == "minecraft:ice" {
                            frost::melt(patch, pos, &state)?;
                        } else {
                            snow::random_tick(patch, pos, &state)?;
                        }
                        assert_eq!(
                            patch.block(pos),
                            Some(block(registry, &mut fields)),
                            "{line}"
                        );
                        if let Some(lamp) = lamp {
                            patch.set(lamp, BlockState::new("minecraft:air"))?;
                        }
                    }
                    _ if disabled => continue,
                    "support" => {
                        counts[1] += 1;
                        patch.set(offset(TOP, 0), block(registry, &mut fields))?;
                        assert_eq!(
                            snow::survives(patch, TOP),
                            take::<bool>(&mut fields),
                            "{line}"
                        );
                    }
                    "plant" => {
                        counts[2] += 1;
                        placement(patch, &mut fields, line)?;
                    }
                    "column" => {
                        counts[3] += 1;
                        column(patch, &mut fields, line)?;
                    }
                    _ => panic!("unexpected row {line}"),
                }
                assert_eq!(fields.next(), None, "{line}");
            }
            assert_eq!(
                counts,
                if disabled {
                    [41, 0, 0, 0]
                } else {
                    [41, 15, 45, 60]
                }
            );
            Ok(())
        })?;
    }
    Ok(())
}
