//! Canvas collects and clears the source before scheduling its paste.
//! Validate both batches before publishing a move so a rejected paste
//! cannot leave the source empty.
use super::*;
use crate::commands::{CloneBlocks, CloneMode};

#[derive(Default)]
pub(super) struct Updates {
    pub(super) reverse_from: Option<usize>,
    pub(super) ticks: Vec<ClonedTick>,
    pub(super) fluids: Vec<crate::fluids::FluidTick>,
}

pub(super) struct ClonedTick {
    pub(super) pos: Pos,
    pub(super) name: String,
    pub(super) delay: i32,
    pub(super) priority: i32,
    pub(super) order: i64,
}

struct Snapshot {
    columns: HashMap<ChunkPos, Column>,
    ticks: Vec<ClonedTick>,
}

fn shifted(pos: Pos, offset: Pos) -> Pos {
    std::array::from_fn(|i| pos[i] + offset[i])
}

impl World {
    fn clone_source(&self, min: Pos, max: Pos, offset: Pos) -> Result<Snapshot, FillError> {
        let center = self.edit_center(min)?;
        let live = self.live.clone();
        self.commit(center, move |chunks| {
            let mut columns = HashMap::new();
            let mut ticks = Vec::new();
            for z in (min[2] >> 4)..=(max[2] >> 4) {
                for x in (min[0] >> 4)..=(max[0] >> 4) {
                    let key = ChunkPos::new(x, z);
                    let loaded = chunks.get(&key).ok_or(FillError::Unloaded)?;
                    let base = loaded.chunk.read().unwrap().clone();
                    columns.insert(
                        key,
                        Column {
                            after: base.clone(),
                            base,
                        },
                    );
                    // LevelTicks copies the whole selected area independently
                    // of the mask. Delays already use relative owner clocks.
                    loaded.copy_block_ticks(|pos, name, delay, priority, order| {
                        if (0..3).all(|i| (min[i]..=max[i]).contains(&pos[i])) {
                            ticks.push(ClonedTick {
                                pos: shifted(pos, offset),
                                name,
                                delay,
                                priority,
                                order,
                            });
                        }
                    })?;
                }
            }
            Batch::validate(&columns, chunks, &live)?;
            Ok(Snapshot { columns, ticks })
        })?
    }

    pub(in crate::play) fn clone_blocks(
        &self,
        source: &World,
        target: &World,
        request: CloneBlocks,
    ) -> Result<usize, FillError> {
        source.edit_bounds(request.begin, request.end)?;
        target.edit_bounds(request.destination, request.destination)?;
        let min: Pos = std::array::from_fn(|i| request.begin[i].min(request.end[i]));
        let max: Pos = std::array::from_fn(|i| request.begin[i].max(request.end[i]));
        let offset: Pos = std::array::from_fn(|i| request.destination[i] - min[i]);
        let end = shifted(max, offset);
        target.edit_bounds(request.destination, end)?;
        let same = std::ptr::eq(source, target);
        if same
            && request.mode == CloneMode::Normal
            && (0..3).all(|i| request.destination[i] <= max[i] && end[i] >= min[i])
        {
            return Err(FillError::Overlap);
        }
        self.edit_volume(min, max)?;
        let moving = request.mode == CloneMode::Move;
        let cross_move = moving && !same;
        let registry = source.registry.as_deref().ok_or(FillError::Unloaded)?;
        let center = target.edit_center(request.destination)?;
        let Snapshot {
            columns: original,
            mut ticks,
        } = source.clone_source(min, max, offset)?;
        let mut columns = Batch::capture(target, request.destination, end)?;
        if moving && same {
            // Shared columns must still be exactly the snapshots we read.
            for (&key, col) in &original {
                let keep = columns.entry(key).or_insert_with(|| Column {
                    base: col.base.clone(),
                    after: col.base.clone(),
                });
                if !Arc::ptr_eq(&keep.base, &col.base) {
                    return Err(FillError::Busy);
                }
            }
        }
        let mut source_records = Records::capture(&original)?;
        let mut target_records = Records::capture(&columns)?;
        let target_registry = target.registry.as_deref().ok_or(FillError::Unloaded)?;
        let mut batch = Batch {
            columns,
            edits: Vec::new(),
            strict: request.strict,
        };
        let mut selected = Vec::new();
        let mut clear = VecDeque::new();
        let mut pasted = HashSet::new();
        let mut count = 0;
        for z in min[2]..=max[2] {
            for y in min[1]..=max[1] {
                for x in min[0]..=max[0] {
                    let pos = [x, y, z];
                    let state = original[&chunk(pos)]
                        .base
                        .block(x, y, z)
                        .ok_or(FillError::Unloaded)?;
                    let id = registry.block_id(state).ok_or(FillError::Unloaded)?;
                    if !request.matches(registry, id) {
                        continue;
                    }
                    let dest = shifted(pos, offset);
                    let record = source_records.before.get(&pos);
                    selected.push((dest, state, record));
                    // Canvas replaces the entire destination with barriers
                    // first. Its final writes count even identical states,
                    // other than barriers themselves.
                    if *state.name() != "minecraft:barrier" {
                        count += 1;
                    }
                    if moving {
                        if same {
                            pasted.insert(dest);
                        }
                        let meta = registry.block_metadata(id).ok_or(FillError::Protected)?;
                        if record.is_some() || meta.solid_render || meta.full_collision {
                            clear.push_back(pos)
                        } else {
                            clear.push_front(pos)
                        }
                    }
                }
            }
        }
        let air = BlockState::new("minecraft:air");
        if !cross_move {
            // Coalesce temporary barriers and overlapping clears while
            // retaining the original source for every paste.
            for pos in clear.drain(..) {
                if !pasted.contains(&pos) {
                    batch.edit_cell(
                        target_registry,
                        &mut target_records,
                        pos,
                        &air,
                        EntityInput::Clone(None),
                    )?;
                }
            }
        }
        let reverse_from = Some(batch.edits.len());
        for (pos, state, record) in selected {
            batch.edit_cell(
                target_registry,
                &mut target_records,
                pos,
                state,
                EntityInput::Clone(record),
            )?;
        }
        batch.finish_staging(target, target_registry, target_records)?;
        ticks.sort_by_key(|tick| tick.order);
        let updates = Updates {
            reverse_from,
            ticks,
            fluids: Vec::new(),
        };
        if cross_move {
            let mut clearing = Batch {
                columns: original,
                edits: Vec::new(),
                strict: request.strict,
            };
            for pos in clear {
                clearing.edit_cell(
                    registry,
                    &mut source_records,
                    pos,
                    &air,
                    EntityInput::Clone(None),
                )?;
            }
            clearing.finish_staging(source, registry, source_records)?;
            source.move_between_levels(
                source.edit_center(min)?,
                clearing,
                target,
                center,
                batch,
                updates,
            )?;
        } else {
            drop(original);
            target.commit_batch(center, batch, updates)?;
        }
        Ok(count)
    }

    fn move_between_levels(
        &self,
        source_center: ChunkPos,
        source: Batch,
        target: &World,
        target_center: ChunkPos,
        paste: Batch,
        updates: Updates,
    ) -> Result<(), FillError> {
        let source_live = self.live.clone();
        let target_live = target.live.clone();
        let source_dirty = self.dirty.clone();
        let target_dirty = target.dirty.clone();
        let target_stores = target.chunk_stores.clone();
        let (source, paste) =
            self.dispatch(source_center, RequestMode::Commit, move |chunks| {
                if !source_live.owns_full_columns(source.columns.keys().copied()) {
                    return Err(FillError::Unloaded);
                }
                Batch::validate_loaded(&source.columns, chunks)?;
                // The source owner holds its chunk store. Borrow the destination
                // store only while its scheduler can guarantee stable ownership.
                // Neither side may wait on a contended destination.
                target_live
                    .try_with_resident_columns(
                        target_center,
                        paste.columns.keys().copied(),
                        |owner| -> Result<(), FillError> {
                            let stores = target_stores.try_lock().map_err(|_| FillError::Busy)?;
                            let destination = stores
                                .get(&owner)
                                .and_then(Weak::upgrade)
                                .ok_or(FillError::Unloaded)?;
                            drop(stores);
                            let mut destination =
                                destination.try_lock().map_err(|_| FillError::Busy)?;
                            Batch::validate_loaded(&paste.columns, &destination)?;
                            source.publish_validated(chunks, &source_dirty);
                            let _publication = target_dirty.publication();
                            paste.publish_validated(&mut destination, &target_dirty);
                            Ok(())
                        },
                    )
                    .map_err(|error| {
                        if error.kind() == io::ErrorKind::WouldBlock {
                            FillError::Busy
                        } else {
                            error.into()
                        }
                    })?
                    .ok_or(FillError::Unloaded)??;
                Ok::<_, FillError>((source, paste))
            })??;

        let source_updates = self.finish_clone(source_center, source, Updates::default());
        let target_updates = target.finish_clone(target_center, paste, updates);
        source_updates.and(target_updates)
    }

    fn finish_clone(
        &self,
        center: ChunkPos,
        batch: Batch,
        updates: Updates,
    ) -> Result<(), FillError> {
        let Batch {
            columns,
            mut edits,
            strict,
        } = batch;
        drop(columns);
        let items = self.ground.clone();
        let circuits = self.circuit.clone();
        let fluids = self.liquid.clone();
        self.commit(center, move |chunks| {
            finish_updates(
                chunks, &items, &circuits, &fluids, &mut edits, strict, updates,
            )
        })?
    }
}

#[cfg(target_os = "linux")]
#[test]
fn cross_dimension_move_validates_destination_before_clearing_block_entities() -> io::Result<()> {
    use crate::commands::{Command, CommandSet};
    use crate::level::{BuiltinDimension, MountedJava};

    let home = tempfile::tempdir()?;
    let java = tempfile::tempdir()?;
    super::super::tests::java_world(java.path());
    let region = java.path().join("DIM-1").join("region");
    std::fs::create_dir_all(&region)?;
    let key = ChunkPos::new(0, 0);
    let column = ChunkData::new_flat(
        key,
        0,
        BuiltinDimension::Nether.sections(),
        &[],
        "minecraft:nether_wastes",
    )
    .map_err(io::Error::other)?;
    crate::storage::write_new_chunks(
        &region,
        key.into(),
        &[column],
        crate::storage::Compression::Gzip,
        124,
    )?;
    let mount = MountedJava::primary(java.path())?
        .dimension(BuiltinDimension::Nether)?
        .unwrap();
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let server = crate::play::LocalServer::start(home.path(), 0, registry.clone())?;
    let source = &server.world;
    let (source_view, _) = source.watch(crate::play::CENTER)?;
    let (mut target, executor) = World::open_java(mount, &PlaySettings::default())?;
    target.registry = Some(registry.clone());
    let (_target_view, _) = target.watch(key)?;
    server.world_command(
        r#"setblock 40 100 40 chest{Items:[{Slot:0b,id:"minecraft:stone",count:2}]} strict"#,
    )?;
    let request = |input| match CommandSet::all().parse(input, [0.; 3], &registry).unwrap() {
        Command::Clone(request) => *request,
        other => panic!("expected clone, got {other:?}"),
    };
    let read = |world: &World, pos| world.block_data(pos, |fields| Ok(fields.clone()));
    let before = read(source, [40, 100, 40])?;
    let rejected =
        request("clone from overworld 40 100 40 40 100 40 to the_nether 1000 64 1000 replace move");
    assert!(matches!(
        source.clone_blocks(source, &target, rejected),
        Err(FillError::Unloaded)
    ));
    assert_eq!(read(source, [40, 100, 40])?, before);

    let valid =
        || request("clone from overworld 40 100 40 40 100 40 to the_nether 8 64 8 replace move");
    let writer = target.commit(key, move |chunks| {
        chunks.get_mut(&key).unwrap().begin_write()
    })?;
    assert!(matches!(
        source.clone_blocks(source, &target, valid()),
        Err(FillError::Busy)
    ));
    assert_eq!(read(source, [40, 100, 40])?, before);
    drop(writer);

    let mut result = Err(FillError::Busy);
    for _ in 0..5 {
        result = source.clone_blocks(source, &target, valid());
        if !matches!(result, Err(FillError::Busy)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(result.map_err(|_| io::Error::other("clone failed"))?, 1);
    assert_eq!(
        *source_view.block([40, 100, 40]).unwrap().name(),
        "minecraft:air"
    );
    let copied = read(&target, [8, 64, 8])?;
    assert_eq!(copied.get("Items"), before.get("Items"));
    assert_eq!(copied.get("y"), Some(&Tag::Int(64)));
    executor.shutdown().unwrap();
    server.shutdown()
}
