//! Leaf distance and plant support share the queue with falling blocks,
//! independent of the random tick speed. Use the same cap as redstone.
use super::*;
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct Updates {
    has_targets: Option<bool>,
    changes: Vec<(u64, Pos)>,
    // Bits 0 and 1 preserve changes below and above for vertical plants.
    // Bit 5 marks a sponge's own placement. Bit 2 marks updateShape and bit 3 onPlace. A deferred frogspawn
    // recheck may need to do both after the same chunk write. Bits 6 and 7
    // retain non-portal neighbor changes in the X and Z planes.
    deferred: HashMap<Pos, (u64, u8)>,
}

fn target(state: &BlockState) -> bool {
    *state.name() == portal::ID
        || garden::replaceable_pair(state)
        || leaves::is_leaf(state)
        || bamboo::is_bamboo(state)
        || chorus::is_chorus(state)
        || *state.name() == dripleaf::BIG
        || *state.name() == dripleaf::STEM
        || *state.name() == garden::hanging::ID
        || vines::kind(state).is_some()
        || aquatic::coral::living(state)
        || *state.name() == garden::CARPET
        || *state.name() == pointed::ID
        || *state.name() == crate::chunk::heart::ID
        || *state.name() == frogspawn::ID
        || *state.name() == lily::ID
        || bubble::target(state)
        || crate::chunk::Campfire::block(state)
        || gravity::grain(state)
        || scaffold::is_scaffold(state)
        || sponge::is_sponge(state)
}

impl Updates {
    // Portal ignition and destination creation suppress neighbor callbacks,
    // but later updates must see the newly populated palette.
    pub(super) fn known_portal(&mut self) {
        self.has_targets = Some(true);
    }

    pub(super) fn pending(&self) -> bool {
        !self.changes.is_empty() || !self.deferred.is_empty()
    }

    pub(super) fn notify(&mut self, pos: Pos, new: &BlockState) {
        if self.has_targets != Some(true) && target(new) {
            self.has_targets = Some(true);
        }
        // Publication and flush share an owner pass. Stamp the edit before
        // splitting it into per-chunk queues so A, B, A stays interleaved.
        thread_local! {
            static NEXT: Cell<u64> = const { Cell::new(0) };
        }
        let order = NEXT.with(|next| next.replace(next.get().wrapping_add(1)));
        self.changes.push((order, pos));
    }
}

fn schedule(
    chunks: &mut Chunks,
    power: &circuit::Simulation,
    pos @ [x, y, z]: Pos,
    neighbor: Option<&BlockState>,
    vertical: u8,
    immediate: &mut Vec<Pos>,
) -> io::Result<()> {
    let Some(loaded) = chunks.get_mut(&cell(pos)) else {
        return Ok(());
    };
    if !loaded.editable || !(-64..320).contains(&y) {
        return Ok(());
    }
    let donor = !power.allows_chunk(loaded);
    let leaves = &mut loaded.farm.leaves;
    // Avoid a read lock per neighbor when no section has a relevant state.
    if !*leaves.has_targets.get_or_insert_with(|| {
        loaded
            .chunk
            .read()
            .unwrap()
            .sections()
            .iter()
            .any(|section| {
                section
                    .block_palette()
                    .is_some_and(|palette| palette.iter().any(target))
            })
    }) {
        return Ok(());
    }
    // This queue also drives support checks for blocks that need the
    // native simulation. Only leaf-distance ticks can be queued here
    // for existing Java terrain.
    if donor
        && !loaded
            .chunk
            .read()
            .unwrap()
            .block(x, y, z)
            .is_some_and(leaves::is_leaf)
    {
        return Ok(());
    }
    // A writer can release its token during this flush. Later requests
    // must still queue behind those waiting for the same destination.
    if !leaves.deferred.is_empty() || loaded.writing.strong_count() != 0 {
        // A recheck can outlive this worker pass or move to another owner.
        // Keep the first request's place even if more neighbors edit it.
        static NEXT_RECHECK: AtomicU64 = AtomicU64::new(0);
        let sides = vertical | (u8::from(neighbor.is_some()) << 2);
        leaves
            .deferred
            .entry(pos)
            .and_modify(|(_, pending)| *pending |= sides)
            .or_insert_with(|| (NEXT_RECHECK.fetch_add(1, Ordering::Relaxed), sides));
        return Ok(());
    }
    let name = {
        let chunk = loaded.chunk.read().unwrap();
        let Some(state) = chunk.block(x, y, z) else {
            return Ok(());
        };
        if *state.name() == portal::ID {
            if portal::affected(state, vertical) {
                immediate.push(pos);
            }
            return Ok(());
        }
        if vertical & 3 != 0 && garden::replaceable_pair(state) {
            immediate.push(pos);
            return Ok(());
        }
        if let Some((name, delay)) = bubble::recheck(&chunk, pos, state, vertical) {
            drop(chunk);
            return loaded.schedule(pos, name, delay, 0, power);
        }
        if crate::chunk::Campfire::block(state) || *state.name() == lily::ID {
            if vertical & 1 != 0 {
                immediate.push(pos);
            }
            return Ok(());
        }
        if *state.name() == crate::chunk::heart::ID {
            drop(chunk);
            if neighbor.is_some() || vertical & 4 != 0 {
                return loaded.schedule(pos, crate::chunk::heart::ID, 1, 0, power);
            }
            return Ok(());
        }
        if *state.name() == frogspawn::ID {
            if neighbor.is_some() || vertical & 4 != 0 {
                immediate.push(pos);
            }
            drop(chunk);
            if vertical & 8 != 0 && !loaded.has_scheduled_tick(pos, frogspawn::ID)? {
                use crate::random::RandomSource;
                let delay =
                    precipitation::with_level_random(|rng| Ok(3600 + rng.next_bounded(8400)))?;
                loaded.schedule_block(pos, frogspawn::ID, delay, 0, power)?;
            }
            return Ok(());
        }
        if scaffold::is_scaffold(state) {
            drop(chunk);
            return loaded.schedule(pos, scaffold::ID, 1, 0, power);
        }
        if sponge::is_sponge(state) {
            // A dry sponge reacts to every neighbor edit and to its own
            // placement. A wet one only checks the dimension once it exists.
            if *state.name() == sponge::DRY || vertical & 32 != 0 {
                immediate.push(pos);
            }
            return Ok(());
        }
        if gravity::grain(state) {
            if (neighbor.is_some() || vertical & 4 != 0) && gravity::powder(state) {
                immediate.push(pos);
            }
            let id = state.name().to_string_lossy();
            drop(chunk);
            return loaded.schedule(pos, &id, 2, 0, power);
        }
        if *state.name() == pointed::ID {
            drop(chunk);
            return if vertical & 3 != 0 {
                pointed::notify(loaded, power, pos, vertical & 3, immediate)
            } else {
                Ok(())
            };
        }
        if aquatic::coral::living(state) || *state.name() == garden::CARPET {
            immediate.push(pos);
            return Ok(());
        }
        if vines::kind(state).is_some() {
            if vertical & 3 != 0 {
                immediate.push(pos);
            }
            return Ok(());
        }
        if *state.name() == garden::hanging::ID {
            immediate.push(pos);
            return Ok(());
        }
        if *state.name() == dripleaf::BIG || *state.name() == dripleaf::STEM {
            if vertical & 3 != 0
                || *state.name() == dripleaf::BIG && (neighbor.is_some() || vertical & 4 != 0)
            {
                immediate.push(pos);
            }
            return Ok(());
        }
        if chorus::is_chorus(state) {
            if *state.name() == chorus::PLANT || vertical & 3 != 2 || vertical & 16 != 0 {
                immediate.push(pos);
            }
            return Ok(());
        }
        if bamboo::is_bamboo(state) {
            let outside = BlockState::new("minecraft:void_air");
            let below = chunk.block(x, y - 1, z).unwrap_or(&outside);
            let above = chunk.block(x, y + 1, z).unwrap_or(&outside);
            let (next, delayed) =
                bamboo::support::shape(below, state, above, usize::from(vertical & 2 != 0));
            if &next != state {
                immediate.push(pos);
            }
            if !delayed {
                return Ok(());
            }
        } else if !neighbor.map_or_else(|| leaves::is_leaf(state), |n| leaves::schedules(state, n))
        {
            return Ok(());
        }
        state.name().to_string_lossy()
    };
    loaded.schedule(pos, &name, 1, 0, power)
}

/// Run after the owner has published an edit, including edits received
/// between ticks. A neighbor with a pending write keeps its own recheck.
pub(super) fn flush_leaves(
    chunks: &mut Chunks,
    power: &circuit::Simulation,
) -> io::Result<Vec<Pos>> {
    let mut immediate = Vec::new();
    let mut changed = Vec::new();
    let mut deferred = Vec::new();
    chunks.visit_pending(|loaded| {
        let updates = &mut loaded.farm.leaves;
        changed.append(&mut updates.changes);
        if loaded.writing.strong_count() == 0 && !updates.deferred.is_empty() {
            deferred.extend(
                updates
                    .deferred
                    .drain()
                    .map(|(pos, (order, up))| (order, pos, up)),
            );
        }
    });
    deferred.sort_unstable();
    for (_, pos, vertical) in deferred {
        schedule(chunks, power, pos, None, vertical, &mut immediate)?;
    }
    changed.sort_unstable();
    for (_, p @ [x, y, z]) in changed {
        // Growth first thickens the column, then writes two lower leaf
        // snapshots. A later explicit write supersedes an earlier shape
        // change at the same position, never its saved support recheck.
        if !immediate.is_empty() {
            immediate.retain(|&pos| pos != p);
        }
        let source = chunks[&cell(p)]
            .chunk
            .read()
            .unwrap()
            .block(x, y, z)
            .cloned();
        let Some(state) = source else { continue };
        // FallingBlock.onPlace queues the new block before its neighbors.
        // A simultaneous shape change shares its earliest scheduled tick.
        if *state.name() == frogspawn::ID
            || aquatic::coral::living(&state)
            || bubble::source(&state)
        {
            schedule(chunks, power, p, None, 8, &mut immediate)?;
        } else if gravity::grain(&state) || scaffold::is_scaffold(&state) {
            schedule(chunks, power, p, None, 0, &mut immediate)?;
        } else if sponge::is_sponge(&state) {
            schedule(chunks, power, p, None, 32, &mut immediate)?;
        }
        // BlockBehaviour.UPDATE_SHAPE_ORDER is W, E, N, S, D, U.
        for face in [4, 5, 2, 3, 0, 1] {
            schedule(
                chunks,
                power,
                offset(p, face),
                Some(&state),
                portal::planes(face, &state)
                    | match face {
                        0 => 2,
                        1 => 1,
                        _ => 16, // Preserve a horizontal update alongside a deferred change above.
                    },
                &mut immediate,
            )?;
        }
    }
    Ok(immediate)
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn interleaved_leaf_requests_keep_owner_order_across_write_rechecks() -> io::Result<()> {
    use crate::nbt::Tag;
    use crate::registry::VANILLA_SNAPSHOT;

    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?));
    world.install_circuit(false, 1_000_000, None);
    let (_view, _) = world.watch(CENTER)?;
    let circuit = world.circuit.clone();
    let targets = |y| [[32, y, 45], [38, y, 32], [32, y, 34]];
    let snapshot = world.call(CENTER, move |chunks| -> io::Result<_> {
        let power = circuit.get().unwrap();
        for y in [67, 70] {
            let center = chunks.get_mut(&CENTER).unwrap();
            for [x, y, z] in targets(y) {
                Arc::make_mut(&mut center.chunk.write().unwrap())
                    .set_block(x, y, z, BlockState::new("minecraft:oak_leaves"))
                    .unwrap();
            }
            let token = (y == 70).then(|| center.begin_write());
            // West, north, west, then a duplicate. Grouping by either
            // source chunk or sorting the destination coordinates fails.
            let air = BlockState::new("minecraft:air");
            for p in [[31, y, 45], [38, y, 31], [31, y, 34], [31, y, 45]] {
                let source = chunks.get_mut(&cell(p)).unwrap();
                source.farm.leaves.notify(p, &air);
            }
            flush_leaves(chunks, power)?;
            if let Some(token) = token {
                let before = chunks[&CENTER].chunk.read().unwrap();
                assert_eq!(before.block_ticks().unwrap().len(), 3);
                drop(before);
                drop(token);
                flush_leaves(chunks, power)?;
            }
        }
        Ok(chunks[&CENTER].chunk.read().unwrap().clone())
    })??;
    executor.shutdown().unwrap();
    let ticks = snapshot.block_ticks().unwrap();
    assert_eq!(ticks.len(), 6);
    for (entry, pos) in ticks.iter().zip([67, 70].into_iter().flat_map(targets)) {
        let Tag::Compound(fields) = entry else {
            panic!("expected SavedTick")
        };
        for (key, n) in ["x", "y", "z"].into_iter().zip(pos) {
            assert_eq!(fields.get(key), Some(&Tag::Int(n)));
        }
    }
    Ok(())
}
