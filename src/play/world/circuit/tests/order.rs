//! Replay the supplied LevelTicks and LevelChunkTicks against the owner
//! queue. One dispatch keeps automatic block ticks out of the comparison.
use super::*;
use std::fmt::Write;

fn trace() -> String {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("ticks.txt");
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
            "parity/redstone/TickOrder.gradle",
            ":canvas-server:rustoliaTickOrder",
        ])
        .arg(format!("-PrustoliaTrace={}", path.display()))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(path).unwrap()
}

use super::super::super::level_ticks::{Activations, transfer};

fn replay(sim: &Simulation, chunks: &mut Chunks, center: ChunkPos, rows: &str) {
    let keys: Vec<_> = grid(center).collect();
    let mut index = TickIndex::default();
    let mut holders = Activations::default();
    let mut requests = 0;
    let mut dispatched = 0;
    let mut steps = 0;
    for (row, line) in rows.lines().enumerate() {
        if line == "reload" {
            // Leave only the serialized block_ticks in each chunk.
            index = TickIndex::default();
            holders.reload(&keys);
            for key in &keys {
                chunks.get_mut(key).unwrap().circuit = Queue::default();
            }
        } else if let Some(args) = line.strip_prefix("active ") {
            let (i, active) = args.split_once(' ').unwrap();
            let key = keys[i.parse::<usize>().unwrap()];
            holders.set(key, active.parse().unwrap());
        } else if let Some(offset) = line.strip_prefix("transfer ") {
            index = transfer(index, center, offset.parse().unwrap());
        } else if let Some(args) = line.strip_prefix("schedule ") {
            let mut fields = args.split_whitespace();
            let key = keys[fields.next().unwrap().parse::<usize>().unwrap()];
            let y: i32 = fields.next().unwrap().parse().unwrap();
            let delay = fields.next().unwrap().parse().unwrap();
            let priority = fields.next().unwrap().parse().unwrap();
            let name = fields.next().unwrap();
            assert_eq!(fields.next(), None);
            let pos = [key.x * 16 + 1, y, key.z * 16 + 1];
            chunks
                .get_mut(&key)
                .unwrap()
                .schedule(pos, name, delay, priority, sim)
                .unwrap();
            requests += 1;
        } else {
            let (cap, expected) = line.strip_prefix("tick ").unwrap().split_once('|').unwrap();
            let mut active = Vec::new();
            let mut activations = Vec::new();
            for &key in &keys {
                let (ticking, order) = holders.status(key);
                if order != 0 && !chunks[&key].circuit.unpacked {
                    activations.push((order, key));
                }
                if ticking {
                    active.push(key);
                }
            }
            sim.activate_blocks(chunks, activations).unwrap();
            let due = index
                .collect(chunks, &sim.dirty, active, cap.parse().unwrap())
                .unwrap();
            dispatched += due.len();
            let mut actual = String::new();
            for tick in due {
                write!(actual, "{}@{} ", tick.pos[1], tick.name).unwrap();
            }
            actual.push('|');
            for &key in &keys {
                let snapshot = chunks[&key].chunk.read().unwrap();
                for entry in snapshot.block_ticks().unwrap() {
                    let tick = ticks::Tick::read(key, entry).unwrap();
                    write!(
                        actual,
                        "{}@{}:{}:{} ",
                        tick.pos[1], tick.name, tick.delay, tick.priority
                    )
                    .unwrap();
                }
            }
            assert_eq!(actual, expected, "center {center:?} trace row {}", row + 1);
            steps += 1;
        }
    }
    assert!(keys.iter().all(|&k| holders.status(k).0));
    assert_eq!((requests, dispatched, steps), (257, 231, 74));
}

fn run(center: ChunkPos, rows: String) {
    let tmp = tempfile::tempdir().unwrap();
    let (world, executor) = start(tmp.path(), false);
    let (_view, _) = world.watch(center).unwrap();
    let circuit = world.circuit.clone();
    let result = world
        .call(center, move |chunks| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                replay(circuit.get().unwrap(), chunks, center, &rows);
            }))
        })
        .unwrap();
    executor.shutdown().unwrap();
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry snapshot"]
fn cross_chunk_tick_order_cap_and_repack_match_canvas() {
    let data = trace();
    let mut grids = data.split("origin ");
    assert_eq!(grids.next(), Some(""));
    for (origin, center) in [("0 0", CENTER), ("3 -2", ChunkPos::new(5, 0))] {
        let (key, rows) = grids.next().unwrap().split_once('\n').unwrap();
        assert_eq!(key, origin);
        run(center, rows.to_owned());
    }
    assert_eq!(grids.next(), None);
}

#[test]
#[ignore = "uses the assembled block registry"]
fn dormant_torch_history_expires_without_a_registered_tick() {
    let tmp = tempfile::tempdir().unwrap();
    let (world, executor) = start(tmp.path(), false);
    let view = manual_view(&world);
    inverter(&world, &view);
    interact(&world, &view, BUTTON);
    advance(&world, 6); // Torch extinguishes at 2, then the lamp at 6.
    assert_eq!(property(&view, TORCH, "lit"), "false");
    assert_eq!(delay(&view, SHADE), None);
    let circuit = world.circuit.clone();
    let ground = world.ground.clone();
    let live = world.live.clone();
    let result = world
        .call(CENTER, move |chunks| -> io::Result<_> {
            let power = circuit.get().unwrap();
            let mut index = TickIndex::default();
            let unregistered = chunks[&EDGE].circuit.active == Some(false);
            for _ in 0..56 {
                power.tick(chunks, &live, ground.get().unwrap(), &mut index, None)?;
            }
            let at_sixty = !chunks[&EDGE].circuit.torches.is_empty();
            power.tick(chunks, &live, ground.get().unwrap(), &mut index, None)?;
            Ok((
                unregistered,
                at_sixty,
                chunks[&EDGE].circuit.torches.is_empty(),
            ))
        })
        .unwrap()
        .unwrap();
    assert_eq!(result, (true, true, true));
    executor.shutdown().unwrap();
}
