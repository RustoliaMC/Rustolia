use super::*;
use crate::climate::BiomePreset;
use crate::fluids::{FluidKind, VANILLA_FLUIDS};
use crate::generation::Generator;
use crate::nbt::Tag;
use crate::registry::VANILLA_SNAPSHOT;
use crate::storage::{self, Compression};
use std::fs;

#[test]
#[ignore = "requires JDK 25, assembled Canvas and the vanilla registry and fluids snapshots"]
fn fluid_post_filter_matches_canvas() -> io::Result<()> {
    let trace = farming::comparisons::canvas(
        "parity/fluids/filter.gradle",
        ":canvas-server:rustoliaFluidFilter",
    )?;
    let registry = RegistrySnapshot::load(VANILLA_SNAPSHOT)?;
    let tables = Fluids::load(VANILLA_FLUIDS, &registry)?;
    let settings = FluidSettings::default();
    let mut overrides = Vec::new();
    let mut counts = [0; 2];
    for line in trace.lines() {
        let mut fields = line
            .split_ascii_whitespace()
            .map(|v| v.parse::<i32>().unwrap());
        let expected = fields.next().unwrap() as usize;
        let default = fields.next().unwrap() as u32;
        overrides.clear();
        while let Some(x) = fields.next() {
            let pos = [x, fields.next().unwrap(), fields.next().unwrap()];
            overrides.push((pos, fields.next().unwrap() as u32));
        }
        let origin = [0, 64, 0];
        assert_eq!(overrides[0].0, origin);
        let keep = tables.needs_post_processing(&registry, &settings, origin, |x, y, z| {
            Some(
                overrides
                    .iter()
                    .find(|v| v.0 == [x, y, z])
                    .map_or(default, |v| v.1),
            )
        })?;
        assert_eq!(usize::from(keep), expected, "{line}");
        counts[expected] += 1;
    }
    assert_eq!(counts, [142_349, 27_013]);
    Ok(())
}

const DELAYED: [i32; 3] = [33, 70, 33];

const OLD: ChunkPos = ChunkPos::new(2, 4);

fn fixture(dir: &Path, generator: &Generator, edge: bool) -> io::Result<()> {
    // Isolate the promotion boundary from procedural terrain. Give this
    // seeded save an open seam, a waterlogged shape and a saved lava tick.
    let metadata = generator.preview_metadata();
    fs::write(dir.join("rustolia.terrain"), crate::generation::MARKER)?;
    fs::write(dir.join("terrain.seed"), &metadata)?;
    fs::write(
        dir.join("terrain.spawn"),
        format!("{metadata}spawn v1 40 64 40\n"),
    )?;
    let mut data = Vec::new();
    for key in grid(CENTER).chain(grid(OLD).filter(|p| edge && !visible(CENTER, *p))) {
        let mut chunk = storage::flat_chunk(key);
        if key == CENTER {
            let water = BlockState::new("minecraft:water").with_property("level", "0");
            chunk.set_block(47, 64, 40, water).unwrap();
            let slab = BlockState::new("minecraft:oak_slab")
                .with_property("type", "bottom")
                .with_property("waterlogged", "true");
            chunk.set_block(40, 64, 36, slab).unwrap();
            let mut ticks = FluidTicks::default();
            ticks.schedule(0, FluidTick::new(DELAYED, FluidKind::Lava, 20000));
            ticks.save_chunk(&mut chunk, 0)?;
            if edge {
                let Tag::Compound(mut tick) = chunk.fluid_ticks().unwrap()[0].clone() else {
                    panic!()
                };
                tick.insert("i", Tag::String("minecraft:observer".into()));
                chunk.push_block_tick(Tag::Compound(tick));
            }
        }
        let mut nbt = chunk.preview_nbt();
        nbt.insert("rustolia:terrain", Tag::String(generator.stage().into()));
        if key == CENTER {
            let mut posts = vec![Tag::List(vec![]); 24];
            posts[7] = Tag::List(vec![Tag::Short(0x8f8)]);
            posts[8] = Tag::List(vec![
                Tag::Short(0x80f),
                Tag::Short(0x408),
                Tag::Short(0x80f),
            ]);
            nbt.insert("PostProcessing", Tag::List(posts));
        }
        data.push(ChunkData::from_nbt(nbt).unwrap());
    }
    storage::write_new_chunks(dir, save::REGION, &data, Compression::Deflate, 0)
}

#[test]
#[ignore = "requires vanilla registry, fluids, climate and terrain snapshots"]
fn fluid_post_modes_cross_chunk_once_and_keep_shapes_and_saved_ticks() -> io::Result<()> {
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let fluids = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
    for mode in [Mode::Disabled, Mode::Vanilla, Mode::Filtered] {
        let dir = tempfile::tempdir()?;
        for first in [true, false] {
            let generator = Generator::load(registry.clone(), BiomePreset::Overworld, 0)?;
            if first {
                fixture(dir.path(), &generator, false)?;
            }
            let settings = PlaySettings {
                // An already serviced DISABLED list must stay inert on restart.
                fluid_post_processing_algorithm: if first { mode } else { Mode::Vanilla },
                ..Default::default()
            };
            let (mut world, executor) = World::terrain(dir.path(), &settings, generator)?;
            world.registry = Some(registry.clone());
            world.install_ground(
                dir.path(),
                registry.clone(),
                Default::default(),
                Default::default(),
            )?;
            world.install_fluids(fluids.clone());
            let (view, _) = world.watch(CENTER)?;
            let center = view.chunk(CENTER).unwrap();
            let east = view.chunk(ChunkPos::new(3, 2)).unwrap();
            let expected = if mode == Mode::Disabled {
                "minecraft:air"
            } else {
                "minecraft:water"
            };
            assert_eq!(*east.block(48, 64, 40).unwrap().name(), expected);
            assert_eq!(*center.block(41, 64, 36).unwrap().name(), expected);
            assert!(center.fluid_post_positions().is_none());
            let nbt = center.to_nbt();
            let Some(Tag::List(posts)) = nbt.get("PostProcessing") else {
                panic!()
            };
            assert_eq!(posts[7], Tag::List(vec![Tag::Short(0x8f8)]));
            assert_eq!(posts[8], Tag::List(vec![Tag::Short(0x408)]));
            let mut ticks = FluidTicks::default();
            ticks.load_chunk(&center, 0)?;
            assert!(ticks.contains(DELAYED, FluidKind::Lava));
            if mode == Mode::Disabled {
                assert_eq!(ticks.len(), 1);
                assert!(east.fluid_ticks().unwrap().is_empty());
            }
            world.save_chunks()?;
            executor.shutdown().unwrap();
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires vanilla registry, fluids, climate and terrain snapshots"]
fn fluid_post_admission_precedes_saved_clocks_and_retries_after_failure() -> io::Result<()> {
    fn delays(data: &ChunkData) -> [i32; 2] {
        [data.block_ticks().unwrap(), data.fluid_ticks().unwrap()].map(|list| {
            let Tag::Compound(tick) = &list[0] else {
                panic!()
            };
            let Some(&Tag::Int(t)) = tick.get("t") else {
                panic!()
            };
            t
        })
    }

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let fluids = Arc::new(Fluids::load(VANILLA_FLUIDS, &registry)?);
    let generator = Generator::load(registry.clone(), BiomePreset::Overworld, 0)?;
    fixture(dir.path(), &generator, true)?;
    let settings = PlaySettings {
        rate: TickRate::new(100.).unwrap(),
        fluid_post_processing_algorithm: Mode::Vanilla,
        ..Default::default()
    };
    let (mut world, executor) = World::terrain(dir.path(), &settings, generator)?;
    world.registry = Some(registry.clone());
    world.install_ground(dir.path(), registry, Default::default(), Default::default())?;
    world.install_circuit(false, 1_000_000, None);
    world.install_fluids(fluids);
    let (old, _) = world.watch(OLD)?;
    // Simulate an incoming view whose ticket has already promoted the
    // overlapping edge, but its new columns are still being loaded.
    world
        .live
        .add_ticket(CENTER, u32::MAX, ENTITY_TICKING_LEVEL, 0)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while world.live.chunk_state(CENTER).unwrap().tick_activation == 0 {
        assert!(Instant::now() < deadline);
        world.call(OLD, |_| ())?;
    }
    for _ in 0..3 {
        world.call(OLD, |_| ())?;
    }
    assert_eq!(delays(&old.chunk(CENTER).unwrap()), [20000; 2]);

    // A malformed late column must not consume any earlier posts.
    let valid = world.save.load(CENTER, Some(OLD))?.pop().unwrap().data;
    let mut damaged = (*valid).clone();
    damaged.set_fluid_ticks(vec![Tag::Int(1)]);
    world.save.write(&damaged)?;
    assert!(world.watch_from(CENTER, Some(&old)).is_err());
    world.save.write(&valid)?;
    let writer = world.call(OLD, |chunks| chunks.get_mut(&CENTER).unwrap().begin_write())?;
    assert!(
        matches!(world.watch_from(CENTER, Some(&old)), Err(e) if e.kind() == io::ErrorKind::WouldBlock)
    );
    drop(writer);
    let pending = old.chunk(CENTER).unwrap();
    assert!(pending.fluid_post_positions().is_some());
    assert_eq!(delays(&pending), [20000; 2]);

    let (_view, _) = world.watch_from(CENTER, Some(&old))?;
    world
        .live
        .remove_ticket(CENTER, u32::MAX, ENTITY_TICKING_LEVEL)
        .unwrap();
    let promoted = world.call(CENTER, |chunks| {
        chunks[&CENTER].chunk.read().unwrap().clone()
    })?;
    assert!(promoted.fluid_post_positions().is_none());
    let [blocks, fluids] = delays(&promoted);
    assert_eq!(blocks, fluids);
    assert!(blocks < 20000);
    world.save_chunks()?;
    executor.shutdown().unwrap();
    assert!(world.watch(CENTER).is_err());
    Ok(())
}
