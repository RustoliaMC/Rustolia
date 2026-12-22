//! Canvas collects and clears the source before scheduling its paste.
//! Copy pastes can span owners. A move uses one validated publication so a
//! rejected paste cannot leave the source empty.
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
        if moving && !same {
            return Err(FillError::MoveWorld);
        }
        let registry = source.registry.as_deref().ok_or(FillError::Unloaded)?;
        let center = target.edit_center(request.destination)?;
        let Snapshot {
            columns: original,
            mut ticks,
        } = source.clone_source(min, max, offset)?;
        let mut columns = Batch::capture(target, request.destination, end)?;
        if moving {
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
        let source_records = Records::capture(&original)?;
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
                        pasted.insert(dest);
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
        // Coalesce the temporary barriers and overlapping clears while
        // retaining the old source for every paste, even an in-place move.
        for pos in clear {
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
        drop(original);
        ticks.sort_by_key(|tick| tick.order);
        target.commit_batch(
            center,
            batch,
            Updates {
                reverse_from,
                ticks,
                fluids: Vec::new(),
            },
        )?;
        Ok(count)
    }
}
