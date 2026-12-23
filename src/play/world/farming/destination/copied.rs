//! Copies have no farming or fluid simulation. Limit destination writes to
//! the same full, inline storage and guarded installation as inventory edits.
use super::*;

pub(in crate::play::world::farming) struct Plan<T> {
    pub blocks: Vec<(Pos, BlockState)>,
    pub fire: Option<(Pos, i32)>,
    pub result: T,
}

pub(super) fn can_replace(meta: &crate::registry::BlockMetadata, is_end: bool) -> bool {
    // EndPlatformFeature destroys changed non-air blocks before it writes
    // the platform. Never skip a potential item or XP award on a copy.
    if is_end {
        return meta.is_air;
    }
    meta.is_air
        || (meta.destroy_speed >= 0.
            && !meta.has_fluid
            && !meta.dynamic_shape
            && !meta.signal_source
            && (meta.replaceable || meta.full_collision))
}

pub(in crate::play::world::farming) fn apply<T: Send + 'static>(
    world: &World,
    center: ChunkPos,
    columns: Vec<ChunkPos>,
    touched: Vec<ChunkPos>,
    approve: impl FnOnce(&Chunks) -> io::Result<Option<Plan<T>>> + Send + 'static,
) -> io::Result<Option<T>> {
    let mut stripes = columns.into_iter().map(stripe).collect::<Vec<_>>();
    stripes.sort_unstable();
    stripes.dedup();
    let _guards = stripes
        .into_iter()
        .map(|idx| world.files[idx].lock().unwrap())
        .collect::<Vec<_>>();

    // Reject a stale copy before calling plugins, then check again at the
    // actual write, including no-op columns. Neither check runs on an owner.
    if world.save.stage(&[], &touched)?.is_none() {
        return Ok(None);
    }
    let Some((updates, changes, _tokens, result)) =
        world.call(center, move |chunks| -> io::Result<_> {
            let Some(Plan {
                blocks,
                fire,
                result,
            }) = approve(chunks)?
            else {
                return Ok(None);
            };
            let mut updates: HashMap<_, Arc<ChunkData>> = HashMap::new();
            let mut changes = Vec::new();
            for (pos @ [x, y, z], state) in blocks {
                let key = cell(pos);
                let current = chunks[&key].chunk.read().unwrap();
                if updates.get(&key).unwrap_or(&current).block(x, y, z) == Some(&state) {
                    continue;
                }
                let data = Arc::make_mut(updates.entry(key).or_insert_with(|| current.clone()));
                let old = data
                    .set_block(x, y, z, state.clone())
                    .map_err(io::Error::other)?;
                changes.push((pos, old, state, data.block_revision()));
            }
            if let Some((pos, delay)) = fire {
                let data = updates
                    .get_mut(&cell(pos))
                    .ok_or_else(|| invalid("missing copied ignition column"))?;
                Arc::make_mut(data).schedule_copied_fire(pos, delay)?;
            }
            let tokens = updates
                .keys()
                .map(|key| chunks.get_mut(key).unwrap().begin_write())
                .collect::<Vec<_>>();
            Ok(Some((updates, changes, tokens, result)))
        })??
    else {
        return Ok(None);
    };
    if updates.is_empty() {
        return Ok(Some(result));
    }
    let mut snapshots = updates.values().map(Arc::as_ref).collect::<Vec<_>>();
    snapshots.sort_unstable_by_key(|c| (c.pos().x, c.pos().z));
    let Some(receipt) = world.save.stage(&snapshots, &touched)? else {
        return Ok(None);
    };
    receipt.commit(world, center, move |chunks, installed| {
        for (key, data) in updates {
            chunks.get_mut(&key).unwrap().replace(data);
        }
        installed.done();
        let mut publication = watchers::Publication::new(changes.len());
        for (pos, old, state, revision) in changes {
            publication.push(
                chunks.get_mut(&cell(pos)).unwrap(),
                pos,
                &old,
                &state,
                false,
                revision,
            );
        }
        publication.finish();
        Some(result)
    })
}
