//! Exercise 26.3 postprocessing and live scheduled ticks separately. The
//! saved entries must come from the bound provider, never a test scheduler.
use super::*;
use crate::assets_path::resolve;
use crate::chunk::DATA_VERSION;
use crate::climate::BiomePreset;
use crate::fluids::{Fluids, VANILLA_FLUIDS};
use crate::generation::Generator;
use crate::level::{ANVIL_VERSION, BuiltinDimension, LevelMetadata, MountedJava, Spawn};
use crate::nbt::{Compound, Tag};
use crate::registry::VANILLA_SNAPSHOT;
use crate::storage::{Compression, write_new_chunks};
use crate::tick::Action;

const EAST: ChunkPos = ChunkPos::new(3, 2);
const BASE: [i32; 3] = [40, 64, 40];
const TOP: [i32; 3] = [40, 65, 40];
const NORTH: [i32; 3] = [40, 65, 39];
const OUTLET: [i32; 3] = [40, 65, 38];

fn source(registry: Arc<RegistrySnapshot>) -> io::Result<ChunkData> {
    let generator =
        Generator::load(registry.clone(), BiomePreset::Overworld, 12345)?.fresh_preview(false)?;
    // Stone through Y 65. The first mark grows a two-cell bubble column.
    // Its sides schedule gravel, sand and water. The second mark revisits
    // the upper bubble and requests a block tick on that same fluid cell.
    let mut chunk = ChunkData::new_flat(
        CENTER,
        -4,
        24,
        &[(130, BlockState::new("minecraft:stone"))],
        "minecraft:plains",
    )
    .map_err(io::Error::other)?;
    chunk.bind_live_blocks(BuiltinDimension::Overworld, registry.clone());
    for ([x, y, z], name) in [
        ([40, 63, 40], "minecraft:magma_block"),
        (BASE, "minecraft:water"),
        (TOP, "minecraft:water"),
        (NORTH, "minecraft:water"),
        (OUTLET, "minecraft:air"),
        ([39, 64, 40], "minecraft:gravel"),
        ([41, 64, 40], "minecraft:sand"),
    ] {
        chunk
            .set_block(x, y, z, BlockState::new(name))
            .map_err(io::Error::other)?;
    }
    let mut fields = chunk.into_nbt();
    let mut rows = vec![Tag::List(Vec::new()); 24];
    rows[8] = Tag::List(vec![Tag::Short(0x808), Tag::Short(0x818)]);
    fields.insert("PostProcessing", Tag::List(rows));
    let mut input = ChunkData::from_nbt(fields).map_err(io::Error::other)?;
    input.bind_live_blocks(BuiltinDimension::Overworld, registry);
    let before = Arc::new(input);
    let images = HashMap::from([(CENTER, before.clone())]);
    let mut groups = generator.fresh_activation(&[CENTER], &images, |_, _| None)?;
    assert_eq!(groups.len(), 1, "the provider declined the control");
    let mut group = groups.pop().unwrap();
    assert_eq!(group.len(), 1);
    let mut result = Arc::unwrap_or_clone(group.pop().unwrap());
    assert!(before.terrain_marks().is_some());
    assert!(result.terrain_rows_empty());
    let block = result.block_ticks().map_err(io::Error::other)?;
    let fluid = result.fluid_ticks().map_err(io::Error::other)?;
    assert_eq!(block.len(), 3);
    assert_eq!(fluid.len(), 3);
    for (entry, kind, delay) in [
        (&block[0], "minecraft:gravel", 2),
        (&block[1], "minecraft:sand", 2),
        (&block[2], "minecraft:bubble_column", 5),
    ] {
        assert_eq!(field(entry, "i"), &Tag::String(kind.into()));
        assert_eq!(field(entry, "t"), &Tag::Int(delay));
    }
    for entry in fluid {
        assert_eq!(field(entry, "i"), &Tag::String("minecraft:water".into()));
        assert_eq!(field(entry, "t"), &Tag::Int(5));
    }
    // Make the scheduled block recheck observable by removing the lower
    // segment before the first ticking promotion. No tick list is edited.
    // Its old fluid entry is stale. The north source can fill the outlet.
    let [x, y, z] = BASE;
    result
        .set_block(x, y, z, BlockState::new("minecraft:stone"))
        .map_err(io::Error::other)?;
    Ok(result)
}

fn field<'a>(row: &'a Tag, name: &str) -> &'a Tag {
    let Tag::Compound(values) = row else {
        panic!("expected a tick")
    };
    values.get(name).unwrap()
}

fn mounted(dir: &TestDir, chunk: ChunkData) -> io::Result<()> {
    // Keep one real writable neighbor for the cross-chunk lease control.
    // No generation settings, so unpopulated surrounding slots stay read-only.
    let version = [
        ("Id", Tag::Int(DATA_VERSION)),
        ("Series", Tag::String("main".into())),
    ]
    .into_iter()
    .collect();
    let fields: Compound = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        ("version", Tag::Int(ANVIL_VERSION)),
        ("Version", Tag::Compound(version)),
    ]
    .into_iter()
    .collect();
    let mut meta =
        LevelMetadata::from_nbt([("Data", Tag::Compound(fields))].into_iter().collect())?;
    meta.set_name("Activation tick test");
    meta.set_spawn(Spawn {
        pos: [40, 66, 40],
        ..Default::default()
    })?;
    meta.write_new(dir.0.join("level.dat"))?;
    let region = dir.0.join("region");
    fs::create_dir(&region)?;
    let east = crate::storage::flat_chunk(EAST);
    write_new_chunks(region, REGION, &[chunk, east], Compression::Gzip, 1)
}

fn inspect(world: &World, view: &View, exercise_guards: bool) -> io::Result<Vec<Arc<ChunkData>>> {
    let power = world.circuit.clone();
    let fluids = world.liquid.clone();
    let residents = world.mobs.clone();
    let ground = world.ground.clone();
    let live = world.live.clone();
    let before = view.chunk(CENTER).unwrap();
    world.call(CENTER, move |chunks| -> io::Result<_> {
        assert!(live.owns(CENTER));
        assert!(chunks[&CENTER].editable && chunks[&CENTER].copied);
        let ready = live.tick_readiness(CENTER).unwrap();
        assert_ne!(ready.tick_activation, 0);
        assert!(matches!(
            ready.status,
            FullChunkStatus::BlockTicking | FullChunkStatus::EntityTicking
        ));
        let mut blocks = level_ticks::TickIndex::default();
        let mut liquids = level_ticks::TickIndex::default();
        let flow = fluids.get().unwrap();
        let items = ground.get().unwrap();
        let mut step =
            |chunks: &mut Chunks, blocks: &mut level_ticks::TickIndex| -> io::Result<_> {
                // Same owner and live readiness checks as the game loop.
                let active = flow.begin_tick(chunks, &live)?;
                power.get().unwrap().tick(
                    chunks,
                    &live,
                    items,
                    blocks,
                    Some(farming::Scheduled {
                        sim: residents.get().unwrap(),
                        flow: Some(flow),
                    }),
                )?;
                flow.tick(chunks, items, active, &mut liquids)?;
                Ok(chunks[&CENTER].chunk.read().unwrap().clone())
            };
        if exercise_guards {
            // A leased writer or a read-only snapshot cannot age or drain
            // either queue. Keep the actual Java mount identity throughout.
            chunks.get_mut(&CENTER).unwrap().editable = false;
            for _ in 0..6 {
                assert!(Arc::ptr_eq(&step(chunks, &mut blocks)?, &before));
            }
            let loaded = chunks.get_mut(&CENTER).unwrap();
            loaded.editable = true;
            // Both the source and the fluid notification neighborhood
            // must be free of writers before either clock can advance.
            for owner in [CENTER, EAST] {
                assert!(chunks[&owner].editable && chunks[&owner].copied);
                let writer = chunks.get_mut(&owner).unwrap().begin_write();
                for _ in 0..6 {
                    assert!(Arc::ptr_eq(&step(chunks, &mut blocks)?, &before));
                }
                drop(writer);
            }
            // During bootstrap the live farming dispatcher may still be
            // absent. A block-only pass must not consume work it cannot run.
            for _ in 0..6 {
                power
                    .get()
                    .unwrap()
                    .tick(chunks, &live, items, &mut blocks, None)?;
                assert!(Arc::ptr_eq(&chunks[&CENTER].chunk.read().unwrap(), &before));
            }
            // A dispatcher with no fluid listener is also insufficient.
            // Mix in a stale live observer request at the repaired stone.
            // Only that request should drain. Publishing the shorter list
            // must keep the deferred bubble registered for a later tick.
            let circuit = power.get().unwrap();
            let loaded = chunks.get_mut(&CENTER).unwrap();
            loaded.schedule(BASE, "minecraft:observer", 1, 0, circuit)?;
            assert_eq!(loaded.chunk.read().unwrap().block_ticks().unwrap().len(), 4);
            for _ in 0..6 {
                circuit.tick(
                    chunks,
                    &live,
                    items,
                    &mut blocks,
                    Some(farming::Scheduled {
                        sim: residents.get().unwrap(),
                        flow: None,
                    }),
                )?;
                let current = chunks[&CENTER].chunk.read().unwrap();
                assert_eq!(
                    current.block_ticks().unwrap(),
                    before.block_ticks().unwrap()
                );
                assert_eq!(
                    current.fluid_ticks().unwrap(),
                    before.fluid_ticks().unwrap()
                );
                assert_eq!(current.block_revision(), before.block_revision());
            }
        }
        let mut snapshots = vec![chunks[&CENTER].chunk.read().unwrap().clone()];
        for _ in 0..16 {
            snapshots.push(step(chunks, &mut blocks)?);
        }
        Ok(snapshots)
    })?
}

fn drive(
    dir: &TestDir,
    registry: &Arc<RegistrySnapshot>,
    fluids: &Arc<Fluids>,
    exercise_guards: bool,
) -> io::Result<(Vec<Arc<ChunkData>>, Vec<[i32; 3]>)> {
    let settings = PlaySettings::default();
    let (mut world, executor) = World::open_java(MountedJava::primary(&dir.0)?, &settings)?;
    assert!(world.in_place_java());
    world.registry = Some(registry.clone());
    // Do not install simulation until the owner is paused. First unpack
    // and every subsequent pass are driven explicitly inside inspect.
    let (view, _) = world.watch(CENTER)?;
    let control = world.live.control(CENTER).unwrap();
    control.post(Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(control.is_frozen());
    world.time = Some(time::Time::start(&dir.0, registry, &world, None)?);
    world.install_ground(
        &dir.0,
        registry.clone(),
        settings.drop_settings,
        settings.orb_settings,
    )?;
    world.install_fluids(fluids.clone());
    world.install_circuit(false, 1_000_000, None);
    let roster = Roster::default();
    world.install_mobs(
        &dir.0,
        registry.clone(),
        roster.entities(),
        &settings,
        false,
    )?;
    let snapshots = inspect(&world, &view, exercise_guards)?;
    let changes = view.changes()?.map(|event| event.pos).collect();
    drop(view);
    executor.shutdown().unwrap();
    world.save_chunks()?;
    Ok((snapshots, changes))
}

#[test]
#[ignore = "requires 26.3 registry, generation and fluids snapshots and CRABGEN_DATA_263"]
fn mounted_generated_ticks_recheck_the_state_and_do_not_replay() -> io::Result<()> {
    let dir = TestDir::new();
    let registry = Arc::new(RegistrySnapshot::load(resolve(VANILLA_SNAPSHOT))?);
    let fluids = Arc::new(Fluids::load(resolve(VANILLA_FLUIDS), &registry)?);
    let activated = source(registry.clone())?;
    let protected = activated.block_ticks().map_err(io::Error::other)?[..2].to_vec();
    mounted(&dir, activated)?;
    let (images, changes) = drive(&dir, &registry, &fluids, true)?;
    let state = |chunk: &ChunkData, [x, y, z]: [i32; 3]| {
        chunk.block(x, y, z).unwrap().name().to_string_lossy()
    };
    for (step, chunk) in images.iter().enumerate() {
        assert!(chunk.terrain_rows_empty());
        assert_eq!(state(chunk, BASE), "minecraft:stone");
        if step < 5 {
            assert_eq!(state(chunk, TOP), "minecraft:bubble_column");
            assert_eq!(state(chunk, OUTLET), "minecraft:air");
        } else {
            assert_eq!(state(chunk, TOP), "minecraft:water", "block tick at {step}");
            let [x, y, z] = OUTLET;
            assert_eq!(
                chunk.block(x, y, z),
                Some(&BlockState::new("minecraft:water").with_property("level", "1")),
                "fluid tick at {step}"
            );
        }
    }
    assert_eq!(changes, [TOP, OUTLET]);
    for (step, chunk) in images.iter().enumerate() {
        let blocks = chunk.block_ticks().unwrap();
        // No simulation for Java falling entities yet. Preserve their
        // records byte-for-byte while processing the other queue entries.
        assert_eq!(blocks.get(..2), Some(protected.as_slice()));
        if step < 5 {
            assert_eq!(blocks.len(), 3);
            assert_eq!(field(&blocks[2], "t"), &Tag::Int(5 - step as i32));
            assert_eq!(chunk.fluid_ticks().unwrap().len(), 3);
            for row in chunk.fluid_ticks().unwrap() {
                assert_eq!(field(row, "t"), &Tag::Int(5 - step as i32));
            }
        } else {
            assert_eq!(blocks.len(), 2);
        }
    }
    assert!(images.last().unwrap().fluid_ticks().unwrap().is_empty());
    let (reopened, replay) = drive(&dir, &registry, &fluids, false)?;
    assert!(replay.is_empty());
    for chunk in reopened {
        assert_eq!(state(&chunk, TOP), "minecraft:water");
        assert_eq!(state(&chunk, OUTLET), "minecraft:water");
        assert_eq!(chunk.block_ticks().unwrap(), protected.as_slice());
        assert!(chunk.fluid_ticks().unwrap().is_empty());
        assert!(chunk.terrain_rows_empty());
    }
    Ok(())
}
