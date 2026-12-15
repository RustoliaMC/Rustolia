//! Replay Canvas LevelTicks<Fluid> on one live owner. Compare the requests
//! dispatched under each cap and every container's packed SavedTick list.
use super::super::level_ticks::{Activations, transfer};
use super::*;
use crate::fluids::{FluidKind, FluidTick, VANILLA_FLUIDS};
use crate::nbt::Tag;
use crate::registry::VANILLA_SNAPSHOT;
use std::fmt::Write;

fn replay(sim: &Simulation, chunks: &mut Chunks, center: ChunkPos, rows: &str) -> io::Result<()> {
    let keys: Vec<_> = grid(center).collect();
    let mut index = TickIndex::default();
    let mut holders = Activations::default();
    let (mut requests, mut dispatched, mut frames, mut packed) = (0, 0, 0, 0);
    for (row, line) in rows.lines().enumerate() {
        if line == "reload" {
            // Rebuild only from the fluid_ticks retained in chunk NBT.
            index = TickIndex::default();
            holders.reload(&keys);
            for key in &keys {
                chunks.get_mut(key).unwrap().liquid = None;
            }
        } else if let Some(args) = line.strip_prefix("active ") {
            let (i, active) = args.split_once(' ').unwrap();
            let key = keys[i.parse::<usize>().unwrap()];
            holders.set(key, active.parse().unwrap());
        } else if let Some(offset) = line.strip_prefix("transfer ") {
            index = transfer(index, center, offset.parse().unwrap());
        } else if let Some(args) = line.strip_prefix("schedule ") {
            let mut fields = args.split_ascii_whitespace();
            let key = keys[fields.next().unwrap().parse::<usize>().unwrap()];
            let y = fields.next().unwrap().parse().unwrap();
            let tick = FluidTick {
                pos: [key.x * 16 + 1, y, key.z * 16 + 1],
                delay: fields.next().unwrap().parse().unwrap(),
                priority: fields.next().unwrap().parse().unwrap(),
                kind: FluidKind::from_name(fields.next().unwrap()).unwrap(),
            };
            assert_eq!(fields.next(), None);
            if sim.schedule(chunks, tick)? {
                sim.flush(chunks, vec![key])?;
            }
            requests += 1;
        } else {
            let (cap, expected) = line.strip_prefix("tick ").unwrap().split_once('|').unwrap();
            let ready = sim.prepare(chunks, |k| holders.status(k))?;
            let due = ready.collect(chunks, &mut index, cap.parse().unwrap());
            sim.flush(chunks, ready.0)?;
            dispatched += due.len();
            let mut actual = String::new();
            for tick in due {
                write!(actual, "{}@{} ", tick.pos[1], tick.kind.name()).unwrap();
            }
            actual.push('|');
            for &key in &keys {
                let data = chunks[&key].chunk.read().unwrap();
                for entry in data.fluid_ticks().map_err(io::Error::other)? {
                    let Tag::Compound(fields) = entry else {
                        panic!("expected a packed fluid tick");
                    };
                    let tick = FluidTick::read(fields)?;
                    assert_eq!(tick.chunk(), key);
                    write!(
                        actual,
                        "{}@{}:{}:{} ",
                        tick.pos[1],
                        tick.kind.name(),
                        tick.delay,
                        tick.priority
                    )
                    .unwrap();
                    packed += 1;
                }
            }
            assert_eq!(actual, expected, "center {center:?} trace row {}", row + 1);
            frames += 1;
        }
    }
    assert!(keys.iter().all(|&k| holders.status(k).0));
    assert_eq!((requests, dispatched, frames, packed), (259, 231, 74, 985));
    Ok(())
}

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry and fluids snapshots"]
fn cross_chunk_fluid_order_cap_and_repack_match_canvas() -> io::Result<()> {
    let trace = farming::comparisons::canvas(
        "parity/fluids/FluidOrder.gradle",
        ":canvas-server:rustoliaFluidOrder",
    )?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let tables = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
    let mut grids = trace.split("origin ");
    assert_eq!(grids.next(), Some(""));
    for (origin, center) in [("0 0", CENTER), ("3 -2", ChunkPos::new(5, 0))] {
        let (key, rows) = grids.next().unwrap().split_once('\n').unwrap();
        assert_eq!(key, origin);
        let rows = rows.to_owned();
        let tmp = tempfile::tempdir()?;
        let (mut world, executor) = World::open(tmp.path(), TickRate::new(80.).unwrap())?;
        world.registry = Some(registry.clone());
        world.install_fluids(tables.clone());
        let (_view, _) = world.watch(center)?;
        let liquid = world.liquid.clone();
        // One owner dispatch keeps automatic flow updates out of the replay.
        let result = world.call(center, move |chunks| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                replay(liquid.get().unwrap(), chunks, center, &rows)
            }))
        })?;
        executor.shutdown().unwrap();
        result.unwrap_or_else(|err| std::panic::resume_unwind(err))?;
    }
    assert_eq!(grids.next(), None);
    Ok(())
}
