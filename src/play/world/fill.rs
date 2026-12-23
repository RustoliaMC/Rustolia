//! Loaded-column fill. Stage palettes on the command worker, then validate
//! every source snapshot in a single region before publishing any changes.
mod biome;
mod clone;
mod place;
use super::*;
use crate::chunk_wire::ChunkIds;
use crate::commands::{Fill, FillMode};
use crate::nbt::{Compound, Tag};
pub(super) use biome::BiomeUpdates;
use clone::Updates;
use std::collections::HashSet;

pub(in crate::play) enum FillError {
    Bounds,
    Overlap,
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
struct Destruction {
    pos: Pos,
    state: u32,
    items: Vec<crate::player_data::Item>,
}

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
    // Structure placement still protects existing block-entity records.
    for entry in data.block_entities().map_err(|_| FillError::Protected)? {
        positions.insert(record_position(entry)?.0);
    }
    Ok(())
}

fn record_position(tag: &Tag) -> Result<(Pos, &Compound), FillError> {
    let Tag::Compound(fields) = tag else {
        return Err(FillError::Protected);
    };
    let [Some(Tag::Int(x)), Some(Tag::Int(y)), Some(Tag::Int(z))] =
        ["x", "y", "z"].map(|key| fields.get(key))
    else {
        return Err(FillError::Protected);
    };
    Ok(([*x, *y, *z], fields))
}

#[derive(Default)]
struct Records {
    before: HashMap<Pos, Compound>,
    changes: HashMap<ChunkPos, HashMap<Pos, Option<Compound>>>,
}

impl Records {
    fn capture(columns: &HashMap<ChunkPos, Column>) -> Result<Self, FillError> {
        let mut records = Self::default();
        for (&key, column) in columns {
            records.capture_column(key, column)?;
        }
        Ok(records)
    }

    fn capture_column(&mut self, key: ChunkPos, column: &Column) -> Result<(), FillError> {
        for entry in column.base.block_entities().map_err(io::Error::other)? {
            let (pos, data) = record_position(entry)?;
            if chunk(pos) != key || self.before.insert(pos, data.clone()).is_some() {
                return Err(FillError::Protected);
            }
        }
        Ok(())
    }

    fn apply(mut self, columns: &mut HashMap<ChunkPos, Column>) -> Result<(), FillError> {
        for (key, mut changes) in self.changes.drain() {
            let column = columns.get_mut(&key).ok_or(FillError::Unloaded)?;
            let mut records = Vec::new();
            for entry in column.base.block_entities().map_err(io::Error::other)? {
                let (pos, _) = record_position(entry)?;
                if let Some(change) = changes.remove(&pos) {
                    records.extend(change.map(Tag::Compound));
                } else {
                    records.push(entry.clone());
                }
            }
            let mut additions: Vec<_> = changes.into_iter().collect();
            additions.sort_unstable_by_key(|(pos, _)| *pos);
            records.extend(
                additions
                    .into_iter()
                    .filter_map(|(_, data)| data.map(Tag::Compound)),
            );
            Arc::make_mut(&mut column.after).set_command_entities(records);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum EntityInput<'a> {
    Place {
        data: Option<&'a Compound>,
        reset: bool,
    },
    Clone(Option<&'a Compound>),
}

fn block_record(
    registry: &RegistrySnapshot,
    pos: Pos,
    state: &BlockState,
    same_block: bool,
    previous: Option<&Compound>,
    input: EntityInput<'_>,
) -> Result<Option<Compound>, FillError> {
    if !registry
        .chunk_metadata(state)
        .ok_or(FillError::Protected)?
        .has_block_entity
    {
        return Ok(None);
    }
    let kind = crate::chunk::command_entity_type(state);
    if registry.block_entity_id(&kind).is_none() {
        return Err(FillError::Protected);
    }
    let same_type = |record: &&Compound| {
        matches!(record.get("id"), Some(Tag::String(id)) if *id == kind.as_str())
    };
    let (original, data) = match input {
        EntityInput::Clone(record) if record.is_some_and(|record| !same_type(&record)) => {
            return Err(FillError::Protected);
        }
        EntityInput::Clone(record) => (record, None),
        EntityInput::Place { data, reset } => (
            previous.filter(|record| !reset && same_block && same_type(record)),
            data,
        ),
    };
    if let (Some(original), None) = (original, data)
        && same_block
        && previous == Some(original)
        && ["x", "y", "z"]
            .into_iter()
            .zip(pos)
            .all(|(key, value)| original.get(key) == Some(&Tag::Int(value)))
    {
        return Ok(Some(original.clone()));
    }
    let mut record = if let Some(original) = original {
        original.clone()
    } else if crate::chunk::Sign::entity_id(&state.name().to_string_lossy()).is_some() {
        crate::chunk::Sign::default().to_nbt_for(pos, &kind)?
    } else if kind == crate::brewing::STAND {
        crate::brewing::BrewingStand::default().to_nbt(pos, registry)?
    } else if let Some(furnace) = crate::furnace::FurnaceKind::from_block(&kind) {
        crate::furnace::Furnace::new(furnace).to_nbt(pos, registry)?
    } else {
        let mut fields: Compound = [("components", Tag::Compound(Compound::new()))]
            .into_iter()
            .collect();
        if matches!(
            kind.as_str(),
            "minecraft:chest"
                | "minecraft:trapped_chest"
                | "minecraft:barrel"
                | "minecraft:dispenser"
                | "minecraft:dropper"
                | "minecraft:hopper"
                | "minecraft:crafter"
                | "minecraft:shelf"
                | "minecraft:chiseled_bookshelf"
        ) {
            fields.insert("Items", Tag::List(Vec::new()));
        }
        fields
    };
    if let Some(data) = data {
        crate::commands::data::Selector::merge_compound(&mut record, data);
    }
    for (key, value) in ["x", "y", "z"].into_iter().zip(pos) {
        record.insert(key, Tag::Int(value));
    }
    record.insert("id", Tag::String(kind.into()));
    record.insert("keepPacked", Tag::Byte(0));
    Ok(Some(record))
}

fn validate_record(
    registry: &RegistrySnapshot,
    state: &BlockState,
    record: &Compound,
) -> io::Result<()> {
    let name = state.name().to_string_lossy();
    let brewing = name == crate::brewing::STAND;
    if brewing || crate::furnace::FurnaceKind::from_block(&name).is_some() {
        // The live codecs accept an omitted empty inventory in Java saves.
        // Validate the view used by the tick without changing the clone.
        let inventory = if record.get("Items").is_none() {
            let mut fields = record.clone();
            fields.insert("Items", Tag::List(Vec::new()));
            std::borrow::Cow::Owned(fields)
        } else {
            std::borrow::Cow::Borrowed(record)
        };
        if brewing {
            crate::brewing::BrewingStand::from_nbt(&inventory, registry)?;
        } else {
            crate::furnace::Furnace::from_nbt(&inventory, registry)?;
        }
    }
    crate::nbt::write_network(&Tag::Compound(record.clone())).map_err(io::Error::other)?;
    Ok(())
}

/// Locate the other half of an existing multipart block. The caller
/// verifies the reciprocal link against both the original and final states.
fn partner(registry: &RegistrySnapshot, pos: Pos, state: &BlockState) -> Option<Pos> {
    if let Some(bed) = crate::chunk::Bed::from_half(pos, state) {
        return bed.partner(pos);
    }
    if let Some(half) = state.property("half") {
        if *half == "lower" {
            return Some([pos[0], pos[1] + 1, pos[2]]);
        }
        if *half == "upper" {
            return Some([pos[0], pos[1] - 1, pos[2]]);
        }
    }
    use crate::redstone::{direction, offset, piston};
    let block = registry.block_state(registry.block_id(state)?)?;
    let head = block.name == piston::HEAD;
    (head || piston::base(&block.name) && piston::extended(block))
        .then(|| offset(pos, direction(block) ^ usize::from(head)))
}

fn linked(
    registry: &RegistrySnapshot,
    pos: Pos,
    first: &BlockState,
    other: Pos,
    second: &BlockState,
) -> bool {
    if partner(registry, pos, first) != Some(other) || partner(registry, other, second) != Some(pos)
    {
        return false;
    }
    use crate::redstone::{direction, piston};
    let Some(a) = registry
        .block_id(first)
        .and_then(|id| registry.block_state(id))
    else {
        return false;
    };
    let Some(b) = registry
        .block_id(second)
        .and_then(|id| registry.block_state(id))
    else {
        return false;
    };
    if a.name == piston::HEAD || b.name == piston::HEAD {
        let (base, head) = if a.name == piston::HEAD {
            (b, a)
        } else {
            (a, b)
        };
        return piston::base(&base.name)
            && piston::matches_head(head, base.name == piston::STICKY, direction(base));
    }
    first.name() == second.name()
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
        if !columns.keys().all(|&key| live.owns(key)) {
            return Err(FillError::Unloaded);
        }
        Self::validate_loaded(columns, chunks)
    }

    fn validate_loaded(
        columns: &HashMap<ChunkPos, Column>,
        chunks: &Chunks,
    ) -> Result<(), FillError> {
        for (&key, column) in columns {
            let loaded = chunks.get(&key).ok_or(FillError::Unloaded)?;
            if !(loaded.chunk.simulating.load(Ordering::Acquire)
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

    fn stage(
        world: &World,
        request: &Fill,
        min: Pos,
        max: Pos,
        destroy: Option<&BlockState>,
    ) -> Result<(Self, Vec<Destruction>), FillError> {
        let registry = world.registry.as_deref().ok_or(FillError::Unloaded)?;
        let air = BlockState::new("minecraft:air");
        let mut batch = Self {
            columns: Self::capture(world, min, max)?,
            edits: Vec::new(),
            strict: request.mode == FillMode::Strict,
        };
        let mut records = Records::capture(&batch.columns)?;
        let mut destroyed = Vec::new();
        let block_drops = world
            .time
            .as_ref()
            .is_none_or(|time| time.rules().block_drops);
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
                    let old = batch.columns[&chunk(pos)]
                        .base
                        .block(x, y, z)
                        .ok_or(FillError::Unloaded)?;
                    if destroy.is_some_and(|expected| expected != old) {
                        return Err(FillError::Busy);
                    }
                    let before = registry.block_id(old).ok_or(FillError::Unloaded)?;
                    if !request.matches(registry, before)
                        || (request.mode == FillMode::Keep
                            && !registry.block_metadata(before).is_some_and(|m| m.is_air))
                    {
                        continue;
                    }
                    let destroying = request.mode == FillMode::Destroy
                        && !registry.block_metadata(before).is_some_and(|m| m.is_air);
                    if destroying {
                        let mut items = Vec::new();
                        if block_drops {
                            let snapshot = &batch.columns[&chunk(pos)].base;
                            items = world
                                .block_loot_from_snapshot(snapshot, pos, None, false)
                                .map(|(_, drops)| drops)
                                .unwrap_or_default();
                            let name = old.name().to_string_lossy();
                            if name != "minecraft:decorated_pot"
                                && !name.ends_with("shulker_box")
                                && let Ok(slots) =
                                    snapshot.filled_slots(pos, registry, world.barrel_rows)
                            {
                                items.extend(slots.into_iter().flatten());
                            }
                        }
                        destroyed.push(Destruction {
                            pos,
                            state: before,
                            items,
                        });
                    }
                    let (state, data) = if inside && request.mode == FillMode::Hollow {
                        (&air, None)
                    } else {
                        (&request.state, request.data.as_deref())
                    };
                    batch.edit_cell(
                        registry,
                        &mut records,
                        pos,
                        state,
                        EntityInput::Place {
                            data,
                            reset: destroying || destroy.is_some(),
                        },
                    )?;
                }
            }
        }
        batch.finish_staging(world, registry, records)?;
        Ok((batch, destroyed))
    }

    fn edit_cell(
        &mut self,
        registry: &RegistrySnapshot,
        records: &mut Records,
        pos @ [x, y, z]: Pos,
        state: &BlockState,
        input: EntityInput<'_>,
    ) -> Result<(), FillError> {
        let key = chunk(pos);
        let column = self.columns.get_mut(&key).ok_or(FillError::Unloaded)?;
        let old = column.base.block(x, y, z).ok_or(FillError::Unloaded)?;
        let before = registry.block_id(old).ok_or(FillError::Protected)?;
        let previous = records.before.get(&pos);
        let reset = matches!(input, EntityInput::Place { reset: true, .. });
        let record = block_record(
            registry,
            pos,
            state,
            old.name() == state.name(),
            previous,
            input,
        )?;
        if previous != record.as_ref() {
            if let Some(record) = &record {
                validate_record(registry, state, record)?;
            }
            records.changes.entry(key).or_default().insert(pos, record);
        } else if old == state && !reset {
            return Ok(());
        }
        let updated = Arc::make_mut(&mut column.after);
        updated
            .set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        if old == state {
            updated.mark_command_entity_change();
        }
        self.edits.push(Edit {
            pos,
            before,
            revision: updated.block_revision(),
        });
        Ok(())
    }

    fn finish_staging(
        &mut self,
        world: &World,
        registry: &RegistrySnapshot,
        mut records: Records,
    ) -> Result<(), FillError> {
        if !self.strict {
            let edited: HashSet<_> = self.edits.iter().map(|edit| edit.pos).collect();
            let mut removed = HashSet::new();
            let mut partners = Vec::new();
            let range = world.dimension().build_range();
            for &pos @ [x, y, z] in &edited {
                let column = &self.columns[&chunk(pos)];
                let old = column.base.block(x, y, z).ok_or(FillError::Unloaded)?;
                let new = column.after.block(x, y, z).ok_or(FillError::Unloaded)?;
                if old == new {
                    continue;
                }
                let Some(other @ [ox, oy, oz]) = partner(registry, pos, old) else {
                    continue;
                };
                if !range.contains(&oy) || edited.contains(&other) {
                    continue;
                }
                let (old, new) = (old.clone(), new.clone());
                let key = chunk(other);
                if let std::collections::hash_map::Entry::Vacant(entry) = self.columns.entry(key) {
                    let Ok(mut captured) = Self::capture(world, other, other) else {
                        continue;
                    };
                    let column = captured.remove(&key).ok_or(FillError::Unloaded)?;
                    records.capture_column(key, &column)?;
                    entry.insert(column);
                }
                let Some(second) = self.columns[&key].base.block(ox, oy, oz) else {
                    continue;
                };
                if linked(registry, pos, &old, other, second)
                    && !linked(registry, pos, &new, other, second)
                    && removed.insert(other)
                {
                    partners.push(other);
                }
            }
            partners.sort_unstable();
            let air = BlockState::new("minecraft:air");
            for pos in partners {
                self.edit_cell(
                    registry,
                    &mut records,
                    pos,
                    &air,
                    EntityInput::Place {
                        data: None,
                        reset: false,
                    },
                )?;
            }
        }
        records.apply(&mut self.columns)
    }

    fn publish(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        dirty: &Dirty,
    ) -> Result<(), FillError> {
        Self::validate(&self.columns, chunks, live)?;
        self.publish_validated(chunks, dirty);
        Ok(())
    }

    fn publish_validated(&self, chunks: &mut Chunks, dirty: &Dirty) {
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
            let loaded = chunks.get_mut(&key).unwrap();
            let old = column.base.block(x, y, z).unwrap();
            let new = column.after.block(x, y, z).unwrap();
            if !self.strict
                && loaded.registry.as_ref().is_some_and(|registry| {
                    [old, new].into_iter().any(|state| {
                        registry
                            .chunk_metadata(state)
                            .is_some_and(|meta| meta.has_block_entity)
                    })
                })
            {
                loaded.container_changed(edit.pos);
                if old != new {
                    loaded.container_shape_changed(edit.pos);
                }
            }
            changes.push(loaded, edit.pos, old, new, false, edit.revision);
        }
        changes.finish();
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
        self.fill_inner(request, None)
    }

    pub(in crate::play) fn destroy_and_set_block(
        &self,
        request: Fill,
        old: &BlockState,
    ) -> Result<usize, FillError> {
        debug_assert_eq!(request.from, request.to);
        self.fill_inner(request, Some(old))
    }

    fn fill_inner(&self, request: Fill, destroy: Option<&BlockState>) -> Result<usize, FillError> {
        self.edit_bounds(request.from, request.to)?;
        let min: Pos = std::array::from_fn(|i| request.from[i].min(request.to[i]));
        let max: Pos = std::array::from_fn(|i| request.from[i].max(request.to[i]));
        self.edit_volume(min, max)?;
        let center = self.edit_center(min)?;
        let (batch, destroyed) = Batch::stage(self, &request, min, max, destroy)?;
        self.commit_batch_with_drops(center, batch, Updates::default(), destroyed)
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
        batch: Batch,
        updates: Updates,
    ) -> Result<usize, FillError> {
        self.commit_batch_with_drops(center, batch, updates, Vec::new())
    }

    fn commit_batch_with_drops(
        &self,
        center: ChunkPos,
        mut batch: Batch,
        updates: Updates,
        mut destroyed: Vec<Destruction>,
    ) -> Result<usize, FillError> {
        let live = self.live.clone();
        let dirty = self.dirty.clone();
        let circuits = self.circuit.clone();
        let items = self.ground.clone();
        let fluids = self.liquid.clone();
        self.commit(center, move |chunks| {
            let mut pending = Vec::new();
            if destroyed.iter().any(|block| !block.items.is_empty()) {
                Batch::validate(&batch.columns, chunks, &live)?;
                let ground = items.get().ok_or(FillError::Protected)?;
                for block in &mut destroyed {
                    pending.extend(ground.prepare(
                        chunks,
                        ground::Source::Block(block.pos),
                        std::mem::take(&mut block.items),
                    )?);
                }
            }
            batch.publish(chunks, &live, &dirty)?;
            for block in destroyed {
                chunks[&chunk(block.pos)]
                    .effects
                    .level_event_data(block.pos, 2001, block.state);
            }
            if !pending.is_empty()
                && let Some(ground) = items.get()
            {
                ground.publish(pending);
            }
            drop(batch.columns);
            finish_updates(
                chunks,
                &items,
                &circuits,
                &fluids,
                &mut batch.edits,
                batch.strict,
                updates,
            )?;
            Ok(batch.edits.len())
        })?
    }
}

// Canvas queues neighbor notifications until after all writes.
fn finish_updates(
    chunks: &mut Chunks,
    items: &OnceLock<ground::Ground>,
    circuits: &OnceLock<circuit::Simulation>,
    fluids: &OnceLock<liquid::Simulation>,
    edits: &mut [Edit],
    strict: bool,
    updates: Updates,
) -> Result<(), FillError> {
    if let Some(first) = updates.reverse_from {
        edits[first..].reverse();
    }
    if !strict && let Some(ground) = items.get() {
        for edit in edits {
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
            loaded.schedule_block(tick.pos, &tick.name, tick.delay, tick.priority, power)?;
        }
    }
    if !updates.fluids.is_empty()
        && let Some(flow) = fluids.get()
    {
        flow.schedule_placed(chunks, updates.fluids)?;
    }
    Ok(())
}

#[test]
fn bulk_commands_create_copy_move_and_remove_block_entity_records() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let server = crate::play::LocalServer::start(root.path(), 0, registry.clone())?;
    let world = &server.world;
    let (view, _) = world.watch(crate::play::CENTER)?;
    let run = |input| server.world_command(input);
    assert!(
        run(r#"fill 40 100 40 41 100 40 brewing_stand{Items:"invalid"}"#).is_err()
    );
    assert_eq!(*view.block([40, 100, 40]).unwrap().name(), "minecraft:air");
    run(
        r#"fill 40 100 40 41 100 40 minecraft:chest{Items:[{Slot:0b,id:"minecraft:stone",count:2}],components:{"minecraft:custom_data":{copied:1}}}"#,
    )?;
    run("setblock 42 100 40 minecraft:chest strict")?;

    let fields = |pos| world.block_data(pos, |data| Ok(data.clone()));
    let source = fields([40, 100, 40])?;
    assert!(matches!(source.get("Items"), Some(Tag::List(items)) if items.len() == 1));
    assert!(
        matches!(fields([42, 100, 40])?.get("Items"), Some(Tag::List(items)) if items.is_empty())
    );
    run("clone 40 100 40 41 100 40 42 100 40 strict")?;
    let destination = fields([42, 100, 40])?;
    assert_eq!(destination.get("x"), Some(&Tag::Int(42)));
    assert_eq!(destination.get("Items"), source.get("Items"));
    assert_eq!(destination.get("components"), source.get("components"));
    run(r#"setblock 42 100 40 chest{components:{"minecraft:custom_data":{copied:2}}} strict"#)?;
    let changed = fields([42, 100, 40])?;
    assert_ne!(changed.get("components"), destination.get("components"));
    assert_eq!(changed.get("Items"), destination.get("Items"));

    run("clone 40 100 40 41 100 40 41 100 40 replace move")?;
    assert!(fields([40, 100, 40]).is_err());
    assert_eq!(fields([41, 100, 40])?.get("Items"), source.get("Items"));
    run("fill 41 100 40 42 100 40 stone")?;
    let chunk = view.chunk(crate::play::CENTER).unwrap();
    for pos in [[40, 100, 40], [41, 100, 40], [42, 100, 40]] {
        assert!(
            chunk
                .find_block_entity_id(pos, "minecraft:chest")?
                .is_none()
        );
    }
    server.shutdown()
}

#[test]
fn strict_bulk_edits_preserve_neighboring_halves() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let server = crate::play::LocalServer::start(root.path(), 0, registry)?;
    let (view, _) = server.world.watch(crate::play::CENTER)?;
    let run = |input| server.world_command(input);
    run("setblock 40 100 40 oak_door[half=lower] strict")?;
    run("setblock 40 101 40 oak_door[half=upper] strict")?;
    run("clone 40 100 40 40 101 40 41 100 40 strict")?;
    run("fill 40 100 40 40 100 40 air strict")?;
    assert_eq!(
        *view.block([40, 101, 40]).unwrap().name(),
        "minecraft:oak_door"
    );
    run("fill 41 100 40 41 100 40 air")?;
    assert_eq!(*view.block([41, 101, 40]).unwrap().name(), "minecraft:air");
    server.shutdown()
}
