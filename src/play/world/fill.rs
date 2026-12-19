//! Loaded-column fill. Stage palettes on the command worker, then validate
//! every source snapshot in a single region before publishing any changes.
mod biome;
mod clone;
mod place;
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::commands::{Fill, FillMode};
use crate::nbt::Tag;
pub(super) use biome::BiomeUpdates;
use clone::Updates;
use std::collections::HashSet;

pub(in crate::play) enum FillError {
    Bounds,
    Overlap,
    MoveWorld,
    Unloaded,
    Limit(i32, u64),
    Protected,
    Busy,
    Failure(io::Error),
}

impl From<io::Error> for FillError {
    fn from(error: io::Error) -> Self {
        Self::Failure(error)
    }
}

type Pos = [i32; 3];

fn chunk([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

struct Column {
    base: Arc<ChunkData>,
    after: Arc<ChunkData>,
}

struct Edit {
    pos: Pos,
    before: u32,
    revision: u64,
}

struct Batch {
    columns: HashMap<ChunkPos, Column>,
    edits: Vec<Edit>,
    strict: bool,
}

fn ordinary(registry: &RegistrySnapshot, id: u32) -> bool {
    registry
        .block_metadata(id)
        .is_some_and(|m| !m.has_block_entity)
        && registry.block_state(id).is_some_and(|s| {
            !s.name.ends_with("_bed")
                && !s.name.ends_with("_door")
                && !matches!(
                    s.name.as_str(),
                    "minecraft:piston_head" | "minecraft:piston" | "minecraft:sticky_piston"
                )
                && !s
                    .pairs()
                    .any(|(k, v)| k == "half" && matches!(v, "upper" | "lower"))
        })
}

fn protected(data: &ChunkData, positions: &mut HashSet<Pos>) -> Result<(), FillError> {
    // Reject orphaned records as well as blocks whose metadata requires one.
    for entry in data.block_entities().map_err(|_| FillError::Protected)? {
        let Tag::Compound(fields) = entry else {
            return Err(FillError::Protected);
        };
        let [Some(Tag::Int(x)), Some(Tag::Int(y)), Some(Tag::Int(z))] =
            ["x", "y", "z"].map(|key| fields.get(key))
        else {
            return Err(FillError::Protected);
        };
        positions.insert([*x, *y, *z]);
    }
    Ok(())
}

impl Batch {
    fn capture(world: &World, min: Pos, max: Pos) -> Result<HashMap<ChunkPos, Column>, FillError> {
        let mut columns = HashMap::new();
        {
            let index = world.index.lock().unwrap();
            for z in (min[2] >> 4)..=(max[2] >> 4) {
                for x in (min[0] >> 4)..=(max[0] >> 4) {
                    let pos = ChunkPos::new(x, z);
                    let published = index
                        .get(&pos)
                        .and_then(Weak::upgrade)
                        .ok_or(FillError::Unloaded)?;
                    let base = published.read().unwrap().clone();
                    columns.insert(
                        pos,
                        Column {
                            after: base.clone(),
                            base,
                        },
                    );
                }
            }
        }
        Ok(columns)
    }

    fn validate(
        columns: &HashMap<ChunkPos, Column>,
        chunks: &Chunks,
        live: &TickWorld,
    ) -> Result<(), FillError> {
        for (&key, column) in columns {
            let loaded = chunks.get(&key).ok_or(FillError::Unloaded)?;
            if !live.owns(key)
                || !(loaded.chunk.simulating.load(Ordering::Acquire)
                    || loaded.watchers.iter().any(|s| s.strong_count() > 0))
            {
                return Err(FillError::Unloaded);
            }
            if !loaded.editable {
                return Err(FillError::Protected);
            }
            if loaded.writing.strong_count() != 0
                || !Arc::ptr_eq(&loaded.chunk.read().unwrap(), &column.base)
            {
                return Err(FillError::Busy);
            }
        }
        Ok(())
    }

    fn stage(world: &World, request: &Fill, min: Pos, max: Pos) -> Result<Self, FillError> {
        let registry = world.registry.as_deref().ok_or(FillError::Unloaded)?;
        let target = registry
            .block_id(&request.state)
            .ok_or(FillError::Protected)?;
        if !ordinary(registry, target) {
            return Err(FillError::Protected);
        }
        let air = BlockState::new("minecraft:air");
        let air_id = registry.block_id(&air).ok_or(FillError::Protected)?;
        let mut columns = Self::capture(world, min, max)?;
        let mut records = HashSet::new();
        for column in columns.values() {
            protected(&column.base, &mut records)?;
        }
        let mut edits = Vec::new();
        // BlockPos.betweenClosed visits X, then Y, then Z. The original
        // predicate applies even to the air in a hollow selection.
        for z in min[2]..=max[2] {
            for y in min[1]..=max[1] {
                for x in min[0]..=max[0] {
                    let pos = [x, y, z];
                    let inside = (0..3).all(|i| pos[i] != min[i] && pos[i] != max[i]);
                    if inside && request.mode == FillMode::Outline {
                        continue;
                    }
                    let column = columns.get_mut(&chunk(pos)).unwrap();
                    let before = column
                        .base
                        .block(x, y, z)
                        .and_then(|s| registry.block_id(s))
                        .ok_or(FillError::Unloaded)?;
                    let (state, id) = if inside && request.mode == FillMode::Hollow {
                        (&air, air_id)
                    } else {
                        (&request.state, target)
                    };
                    if before == id
                        || !request.matches(registry, before)
                        || (request.mode == FillMode::Keep
                            && !registry.block_metadata(before).is_some_and(|m| m.is_air))
                    {
                        continue;
                    }
                    if !ordinary(registry, before) || records.contains(&pos) {
                        return Err(FillError::Protected);
                    }
                    let updated = Arc::make_mut(&mut column.after);
                    updated
                        .set_block(x, y, z, state.clone())
                        .map_err(io::Error::other)?;
                    edits.push(Edit {
                        pos,
                        before,
                        revision: updated.block_revision(),
                    });
                }
            }
        }
        Ok(Self {
            columns,
            edits,
            strict: request.mode == FillMode::Strict,
        })
    }

    fn publish(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        dirty: &Dirty,
    ) -> Result<(), FillError> {
        Self::validate(&self.columns, chunks, live)?;
        for (&key, column) in &self.columns {
            if Arc::ptr_eq(&column.base, &column.after) {
                continue;
            }
            let loaded = chunks.get_mut(&key).unwrap();
            loaded.replace(column.after.clone());
            dirty.mark(key, loaded);
        }
        let mut changes = watchers::Publication::bulk(self.edits.len(), self.strict);
        for edit in &self.edits {
            let [x, y, z] = edit.pos;
            let key = chunk(edit.pos);
            let column = &self.columns[&key];
            changes.push(
                chunks.get_mut(&key).unwrap(),
                edit.pos,
                column.base.block(x, y, z).unwrap(),
                column.after.block(x, y, z).unwrap(),
                false,
                edit.revision,
            );
        }
        changes.finish();
        Ok(())
    }
}

impl World {
    fn edit_bounds(&self, from: Pos, to: Pos) -> Result<(), FillError> {
        if self.staged_copy() {
            return Err(FillError::Protected);
        }
        self.fill_bounds(from, to)
    }

    fn fill_bounds(&self, from: Pos, to: Pos) -> Result<(), FillError> {
        if TickWorld::is_worker() || self.live.is_stopped() {
            return Err(FillError::Protected);
        }
        let range = self.dimension().build_range();
        for [x, y, z] in [from, to] {
            if !range.contains(&y)
                || !(-30_000_000..30_000_000).contains(&x)
                || !(-30_000_000..30_000_000).contains(&z)
            {
                return Err(FillError::Bounds);
            }
        }
        Ok(())
    }

    pub(in crate::play) fn fill(&self, request: Fill) -> Result<usize, FillError> {
        self.edit_bounds(request.from, request.to)?;
        let min: Pos = std::array::from_fn(|i| request.from[i].min(request.to[i]));
        let max: Pos = std::array::from_fn(|i| request.from[i].max(request.to[i]));
        self.edit_volume(min, max)?;
        let center = self.edit_center(min)?;
        let batch = Batch::stage(self, &request, min, max)?;
        self.commit_batch(center, batch, Updates::default())
    }

    fn edit_volume(&self, min: Pos, max: Pos) -> Result<(), FillError> {
        let volume = (0..3)
            .map(|i| u64::from(min[i].abs_diff(max[i]) + 1))
            .product::<u64>();
        let limit = self
            .time
            .as_ref()
            .map_or(32768, |time| time.rules().max_block_modifications);
        if volume > limit as u64 {
            return Err(FillError::Limit(limit, volume));
        }
        Ok(())
    }

    fn edit_center(&self, min: Pos) -> Result<ChunkPos, FillError> {
        std::iter::once(chunk(min))
            .chain(grid(chunk(min)))
            .find(|&pos| {
                self.live
                    .chunk_state(pos)
                    .is_some_and(|s| s.status == FullChunkStatus::EntityTicking && !s.unloading)
            })
            .ok_or(FillError::Unloaded)
    }

    fn commit_batch(
        &self,
        center: ChunkPos,
        mut batch: Batch,
        updates: Updates,
    ) -> Result<usize, FillError> {
        let live = self.live.clone();
        let dirty = self.dirty.clone();
        let circuits = self.circuit.clone();
        let items = self.ground.clone();
        let fluids = self.liquid.clone();
        self.commit(center, move |chunks| {
            batch.publish(chunks, &live, &dirty)?;
            // Canvas queues neighbor notifications until after all writes.
            // Release staging snapshots first to avoid copying the new
            // columns again on the first circuit or fluid update.
            drop(batch.columns);
            if let Some(first) = updates.reverse_from {
                batch.edits[first..].reverse();
            }
            if !batch.strict
                && let Some(ground) = items.get()
            {
                for edit in &batch.edits {
                    if let Some(power) = circuits.get() {
                        power.notify(chunks, ground, edit.pos, Some(edit.before))?;
                        power.support_loss(chunks, ground, edit.pos, edit.before)?;
                    }
                    if let Some(flow) = fluids.get() {
                        flow.notify(chunks, ground, edit.pos)?;
                    }
                }
            }
            if let Some(power) = circuits.get() {
                for tick in updates.ticks {
                    let loaded = chunks
                        .get_mut(&chunk(tick.pos))
                        .ok_or(FillError::Unloaded)?;
                    loaded.schedule_block(
                        tick.pos,
                        &tick.name,
                        tick.delay,
                        tick.priority,
                        power,
                    )?;
                }
            }
            if !updates.fluids.is_empty()
                && let Some(flow) = fluids.get()
            {
                flow.schedule_placed(chunks, updates.fluids)?;
            }
            Ok(batch.edits.len())
        })?
    }
}
