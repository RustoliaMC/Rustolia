mod create;

use super::*;
use crate::chunk::ChunkData;
use crate::chunk_wire::ChunkIds;
use crate::fluids::{Fluids, VANILLA_FLUIDS};
use crate::level::{BorderState, BuiltinDimension, WorldBorder};
use crate::region::ChunkPos;
use crate::registry::CollisionBox;
use crate::registry::{RegistrySnapshot, VANILLA_SNAPSHOT};
use serde::Deserialize;
use std::collections::HashMap;
use std::io;

#[derive(Deserialize)]
struct Block {
    pos: Pos,
    block: String,
    axis: Option<Axis>,
}

#[derive(Deserialize)]
struct PodiumEdit {
    pos: Pos,
    state: u32,
    destroy: bool,
}

#[derive(Deserialize)]
struct Obstacle {
    pos: Pos,
    min: Point,
    max: Point,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Row {
    Create(create::Case),
    Podium {
        floor: i32,
        saved: Option<i32>,
        active: bool,
        cells: Vec<Block>,
        anchor: Pos,
        edits: Vec<PodiumEdit>,
    },
    Scan {
        at: Pos,
        preferred: Axis,
        low: i32,
        high: i32,
        cells: Vec<Block>,
        empty: Option<Frame>,
        complete: bool,
        area: Option<Frame>,
    },
    Lookup {
        nether: bool,
        pos: Point,
        border: [f64; 4],
        ceiling: Option<i32>,
        target: Pos,
        radius: i32,
        portals: Vec<Frame>,
        expected: Option<Frame>,
    },
    Fit {
        orb: bool,
        position: [i64; 3],
        size: [f32; 2],
        cells: Vec<Obstacle>,
        expected: [i64; 3],
    },
    Travel {
        entry: Frame,
        exit: Frame,
        position: Point,
        size: [f32; 2],
        relative: [i64; 3],
        destination: [i64; 3],
        yaw: f32,
        rotation: [f32; 2],
        velocity: [i64; 3],
        absolute: [f32; 2],
        rotated: [i64; 3],
    },
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and vanilla registry + fluid snapshots"]
fn nether_portal_shapes_and_relative_positions_match_canvas() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let trace = dir.path().join("shapes.jsonl");
    let result = std::process::Command::new(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    })
    .args([
        "--quiet",
        "--no-configuration-cache",
        "--console=plain",
        "-I",
        "parity/portal/shape.gradle",
        ":canvas-server:rustoliaPortalShape",
    ])
    .arg(format!("-PrustoliaTrace={}", trace.display()))
    .output()?;
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let fluids = Fluids::load(VANILLA_FLUIDS, &registry)?;
    let mut counts = [0; 12];
    let mut podiums = [0; 3];
    for (i, line) in std::fs::read_to_string(trace)?.lines().enumerate() {
        match serde_json::from_str::<Row>(line)? {
            Row::Podium {
                floor,
                saved,
                active,
                cells,
                anchor,
                edits,
            } => {
                let read = |p: Pos| {
                    Some(BlockState::new(cells.iter().find(|c| c.pos == p).map_or(
                        if p[1] <= floor {
                            "minecraft:end_stone"
                        } else {
                            "minecraft:air"
                        },
                        |c| c.block.as_str(),
                    )))
                };
                let at = podium::location(saved.map(|y| [0, y, 0]), &registry, read).unwrap();
                assert_eq!(at, anchor, "row {i}");
                let actual = podium::plan(at, active, read).unwrap();
                assert_eq!(actual.len(), edits.len(), "row {i}");
                podiums[0] += 1;
                podiums[1] += edits.len();
                for (step, want) in actual.iter().zip(edits) {
                    assert_eq!(
                        (step.pos, registry.block_id(&step.state), step.destroy),
                        (want.pos, Some(want.state), want.destroy),
                        "row {i}"
                    );
                    podiums[2] += usize::from(step.destroy);
                }
            }
            Row::Create(case) => {
                let n = case.check(i, &registry, &fluids);
                counts[9] += 1;
                counts[10] += i32::from(n != 0);
                counts[11] += n;
            }
            Row::Scan {
                at,
                preferred,
                low,
                high,
                cells,
                empty,
                complete: full,
                area,
            } => {
                let blocks: HashMap<_, _> = cells
                    .into_iter()
                    .map(|c| {
                        let mut block = BlockState::new(c.block.as_str());
                        if let Some(axis) = c.axis {
                            block = block.with_property("axis", axis.name());
                        }
                        (c.pos, block)
                    })
                    .collect();
                let read = |pos| {
                    Some(
                        blocks
                            .get(&pos)
                            .cloned()
                            .unwrap_or_else(|| BlockState::new("minecraft:air")),
                    )
                };
                assert_eq!(
                    find_empty(at, preferred, low..high, read),
                    Ok(empty),
                    "row {i}"
                );
                assert_eq!(
                    complete(at, preferred, low..high, read),
                    Ok(full),
                    "row {i}"
                );
                assert_eq!(rectangle(at, low..high, read), Ok(area), "row {i}");
                counts[0] += 1;
                counts[1] += i32::from(empty.is_some());
                counts[2] += i32::from(full);
                counts[3] += i32::from(area.is_some());
            }
            Row::Lookup {
                nether,
                pos,
                border: [center_x, center_z, size, limit],
                ceiling,
                target,
                radius,
                portals,
                expected,
            } => {
                use BuiltinDimension::{Nether, Overworld};
                let (source, destination) = if nether {
                    (Overworld, Nether)
                } else {
                    (Nether, Overworld)
                };
                let border = BorderState {
                    center_x,
                    center_z,
                    size,
                    ..WorldBorder::default().at(0)
                };
                let mut search = Search::new(source, destination, pos, border, limit as i32);
                search.ceiling = ceiling;
                assert_eq!(search.target, target, "row {i}");
                assert_eq!(search.radius, radius, "row {i}");
                let chunks = snapshot(&search, destination, &portals);
                assert_eq!(search.find(|c| chunks.get(&c)), Ok(expected), "row {i}");
                counts[7] += 1;
                counts[8] += i32::from(expected.is_some());
            }
            Row::Fit {
                orb,
                position,
                size,
                cells,
                expected,
            } => {
                let feet = position.map(|v| f64::from_bits(v as u64));
                let mut boxes = HashMap::<Pos, Vec<CollisionBox>>::new();
                for Obstacle { pos, min, max } in cells {
                    boxes
                        .entry(pos)
                        .or_default()
                        .push(CollisionBox { min, max });
                }
                let read = |p| Some(boxes.get(&p).map(Vec::as_slice).unwrap_or_default());
                let actual = if orb {
                    assert_eq!(size, [0.5, 0.5]);
                    let mut xp = crate::experience::Orb::new(1, [1; 16], 3, feet, [0.; 3])?;
                    xp.unstuck_if_possible(read);
                    xp.pos()
                } else {
                    collision_free(feet, size, read).unwrap()
                };
                assert_eq!(actual.map(|v| v.to_bits() as i64), expected, "row {i}");
                counts[5 + usize::from(orb)] += 1;
            }
            Row::Travel {
                entry,
                exit,
                position,
                size,
                relative,
                destination,
                yaw,
                rotation,
                velocity,
                absolute,
                rotated,
            } => {
                let fraction = entry.relative(position, size);
                let (target, turn) = exit.exit(entry.axis, fraction, size);
                let bits = |v: f64| v.to_bits() as i64;
                assert_eq!(fraction.map(bits), relative, "row {i}");
                assert_eq!(target.map(bits), destination, "row {i}");
                assert_eq!(turn, yaw, "row {i}");
                let (landed, yaw_delta) = exit
                    .landing(Some(entry), position, size, |_| Some(&[]))
                    .unwrap();
                assert_eq!(landed.map(bits), destination, "landing row {i}");
                assert_eq!(yaw_delta, yaw, "landing row {i}");
                let motion = velocity.map(|v| f64::from_bits(v as u64));
                let (new_motion, new_rotation) = exit_motion(motion, rotation, yaw_delta);
                assert_eq!(new_motion.map(bits), rotated, "motion row {i}");
                assert_eq!(
                    new_rotation.map(f32::to_bits),
                    absolute.map(f32::to_bits),
                    "rotation row {i}"
                );
                counts[4] += 1;
            }
        }
    }
    assert_eq!(podiums, [14, 1696, 310]);
    assert_eq!(counts, [62, 12, 12, 18, 64, 11, 8, 16, 13, 22, 20, 528]);
    Ok(())
}

#[test]
fn a_missing_frame_cell_defers_the_scan_and_portal_writes_follow_block_order() {
    for axis in [Axis::X, Axis::Z] {
        let frame = Frame {
            axis,
            min: [15, 64, 15],
            width: 2,
            height: 3,
        };
        let at = frame.min;
        let missing = axis.offset(at, 1, 1);
        let snapshot = |p| {
            if p == missing {
                None
            } else if frame.interior().any(|cell| cell == p) {
                Some(BlockState::new("minecraft:air"))
            } else {
                Some(BlockState::new("minecraft:obsidian"))
            }
        };
        assert_eq!(
            find_empty(at, axis, -64..320, snapshot),
            Err(Unavailable(missing))
        );
        let cells = frame.interior().collect::<Vec<_>>();
        assert_eq!(cells.len(), 6);
        assert_eq!(cells[0], at);
        assert_eq!(
            cells[1],
            if axis == Axis::X {
                [16, 64, 15]
            } else {
                [15, 65, 15]
            }
        );
        let filled = |p| {
            Some(if cells.contains(&p) {
                frame.state()
            } else {
                BlockState::new("minecraft:obsidian")
            })
        };
        assert_eq!(complete(at, axis, -64..320, filled), Ok(true));
        assert_eq!(rectangle(at, -64..320, filled), Ok(Some(frame)));
        assert_eq!(find_empty(at, axis, -64..320, filled), Ok(None));
    }
}

#[test]
fn collision_search_defers_unavailable_or_oversized_snapshots() {
    let pos = [15.75, 64., 0.5];
    let missing = [16, 64, 0];
    let size = [0.6, 1.8];
    assert_eq!(
        collision_free(pos, size, |at| (at != missing).then_some(&[][..])),
        Err(Unavailable(missing))
    );
    assert_eq!(
        collision_free(pos, [4.25, 1.], |_| panic!(
            "oversize entity must skip the search"
        )),
        Ok(pos)
    );
    let many = vec![
        CollisionBox {
            min: [0.; 3],
            max: [1.; 3]
        };
        1025
    ];
    assert_eq!(
        collision_free(pos, size, |at| Some(if at == missing {
            many.as_slice()
        } else {
            &[]
        })),
        Err(Unavailable(missing))
    );
}

fn snapshot(
    search: &Search,
    dest: BuiltinDimension,
    portals: &[Frame],
) -> HashMap<ChunkPos, ChunkData> {
    let [x, _, z] = search.target;
    let margin = search.radius + 4;
    let mut chunks = HashMap::new();
    for cz in (z - margin) >> 4..=(z + margin) >> 4 {
        for cx in (x - margin) >> 4..=(x + margin) >> 4 {
            let coord = ChunkPos::new(cx, cz);
            let chunk = ChunkData::new_flat(
                coord,
                dest.min_section(),
                dest.sections(),
                &[],
                "minecraft:plains",
            )
            .unwrap();
            chunks.insert(coord, chunk);
        }
    }
    for &frame in portals {
        for [x, y, z] in frame.interior() {
            let chunk = chunks.get_mut(&ChunkPos::new(x >> 4, z >> 4)).unwrap();
            let state = if frame.axis == Axis::X {
                BlockState::new("minecraft:nether_portal")
            } else {
                frame.state()
            };
            chunk.set_block(x, y, z, state).unwrap();
        }
    }
    chunks
}

#[test]
fn sparse_portal_view_requires_only_columns_that_can_win_or_tie_and_complete_the_rectangle() {
    use BuiltinDimension::{Nether, Overworld};
    let border = WorldBorder::default().at(0);
    let mut search = Search::new(Overworld, Nether, [64., 64., 64.], border, 29_999_984);
    let exit = Frame {
        min: [8, 64, 8],
        width: 2,
        height: 3,
        axis: Axis::Z,
    };
    let mut chunks = snapshot(&search, Nether, &[exit]);
    chunks.retain(|c, _| c.x == 0 && c.z == 0);
    assert_eq!(search.find(|c| chunks.get(&c)), Ok(Some(exit)));
    assert_eq!(
        exit.landing(None, [0.; 3], [0.6, 1.8], |_| Some(&[])),
        Ok(([8.5, 64., 9.], 90.))
    );
    search.target[0] = 12;
    assert_eq!(
        search.find(|c| chunks.get(&c)),
        Err(Unavailable([16, 64, 8]))
    );
    assert_eq!(search.find_in(|c| chunks.get(&c), |_| true), Ok(Some(exit)));
    search.target[0] = 15;
    chunks
        .get_mut(&ChunkPos::new(0, 0))
        .unwrap()
        .set_block(15, 64, 8, BlockState::new("minecraft:nether_portal"))
        .unwrap();
    assert_eq!(
        search.find(|c| chunks.get(&c)),
        Err(Unavailable([16, 64, 8]))
    );
    assert_eq!(
        search.find_in(|c| chunks.get(&c), |_| true),
        Err(Unavailable([16, 64, 8]))
    );
}

#[test]
fn nether_frame_scan_bounds_open_air_and_rejects_out_of_world_origins() {
    use crate::level::BuiltinDimension::Nether;

    let mut reads = 0;
    let air = BlockState::new("minecraft:air");
    assert_eq!(
        find_empty([0, 150, 0], Axis::X, Nether.build_range(), |_| {
            reads += 1;
            Some(air.clone())
        }),
        Ok(None)
    );
    // Both axes descend at most 21 blocks and check one floor and rim.
    assert_eq!(reads, 2 * (21 + 2));
    for pos in [[i32::MIN, 64, 0], [30_000_000, 64, 0], [0, 64, i32::MAX]] {
        assert_eq!(
            find_empty(pos, Axis::X, Nether.build_range(), |_| panic!(
                "read outside the world"
            )),
            Ok(None)
        );
    }
}
