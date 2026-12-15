//! Neighbor updates staged with World::modify. A sign is itself a legacy
//! solid support, so removing one can also detach a stack or wall chain.
use super::*;

type Extra = (ChunkData, Arc<()>);

pub(super) const ORDER: [usize; 6] = [4, 5, 2, 3, 0, 1];

#[derive(Default)]
pub(in crate::play::world) struct Detachments {
    extra: HashMap<ChunkPos, Extra>,
    removed: Vec<Removal>,
    pub(super) deferred: Vec<(Pos, Pos)>,
}

struct Removal {
    pos: Pos,
    old: BlockState,
    banner: Option<crate::player_data::Item>,
    old_id: u32,
    new: BlockState,
    revision: u64,
}

// Shape checks are directional. In particular a block changing below a
// hanging sign cannot detach it. Wall hangers check canPlace at placement
// only, since their inherited canSurvive always succeeds.
pub(super) fn attached(pos: Pos, state: &BlockState, support: Pos) -> Option<bool> {
    let name = state.name().to_string_lossy();
    if Sign::is_hanging(&name) {
        return Some(
            !name.ends_with("_wall_hanging_sign") && crate::redstone::offset(pos, 1) == support,
        );
    }
    Some(
        (Sign::is_sign(&name) || crate::chunk::Banner::dye_name(&name).is_some())
            && support_pos(pos, state)? == support,
    )
}

impl Detachments {
    pub(in crate::play::world) fn prepare(
        chunks: &mut Chunks,
        center: ChunkPos,
        edited: &mut ChunkData,
        source: Pos,
        registry: &RegistrySnapshot,
        flow: Option<&liquid::Simulation>,
    ) -> Option<Self> {
        let [x, y, z] = source;
        let state = edited.block(x, y, z)?;
        let floor_or_wall = solid(registry, flow, state);
        let ceiling = registry
            .chunk_metadata(state)
            .is_some_and(|m| m.center_support_faces & 1 != 0);
        if floor_or_wall && ceiling {
            return Some(Self::default());
        }
        let sides = if floor_or_wall { 0 } else { 0b111110 } | u8::from(!ceiling);
        Self::walk(chunks, center, edited, source, sides, registry, flow)
    }

    // A resumed edit starts at the missed side only. The changed support
    // may have unrelated signs on its other sides by the time it runs.
    pub(super) fn walk(
        chunks: &mut Chunks,
        center: ChunkPos,
        edited: &mut ChunkData,
        source: Pos,
        sides: u8,
        registry: &RegistrySnapshot,
        flow: Option<&liquid::Simulation>,
    ) -> Option<Self> {
        let mut batch = Self::default();

        // BlockBehaviour.UPDATE_SHAPE_ORDER, depth first. The replacement
        // of a detached sign (air or still water) supports neither kind.
        const UPDATE_LIMIT: usize = 512;
        let mut pending = vec![(source, ORDER.into_iter())];
        while let Some((support, directions)) = pending.last_mut() {
            let Some(side) = directions.next() else {
                pending.pop();
                continue;
            };
            if *support == source && sides & (1 << side) == 0 {
                continue;
            }
            let pos @ [x, y, z] = crate::redstone::offset(*support, side);
            if pos == source {
                continue;
            }
            let target = key(pos);
            let Some(loaded) = chunks.get_mut(&target).filter(|_| visible(center, target)) else {
                // Only a horizontal wall support can cross chunks. Remember
                // real losses, never an air-to-air or other unsupported edit.
                let [sx, sy, sz] = *support;
                if side >= 2
                    && let Some(root) = chunks.get(&key(*support))
                    && root
                        .chunk
                        .read()
                        .unwrap()
                        .block(sx, sy, sz)
                        .is_some_and(|old| solid(registry, flow, old))
                {
                    batch.deferred.push((pos, *support));
                }
                continue;
            };
            let key = target;
            // Read pending edits first. Clone and reserve a neighbor only
            // once we have found a sign attached to the changed support.
            let snapshot = loaded.chunk.read().unwrap().clone();
            let current = if key == edited.pos() {
                &*edited
            } else {
                batch
                    .extra
                    .get(&key)
                    .map_or(snapshot.as_ref(), |(data, _)| data)
            };
            let Some(old) = current.block(x, y, z) else {
                continue;
            };
            if !attached(pos, old, *support)? {
                continue;
            }
            if !loaded.editable
                || loaded.copied
                || loaded.writing.strong_count() != 0 && !batch.extra.contains_key(&key)
            {
                return None;
            }
            let old_id = registry.block_id(old)?;
            // Block.updateOrDestroy delegates to Level.destroyBlock, which
            // installs the sign's fluid state rather than unconditional air.
            let new = if registry.block_metadata(old_id)?.has_fluid {
                BlockState::new("minecraft:water")
            } else {
                BlockState::new("minecraft:air")
            };
            registry.block_id(&new)?;
            let target = if key == edited.pos() {
                &mut *edited
            } else {
                &mut batch
                    .extra
                    .entry(key)
                    .or_insert_with(|| ((*snapshot).clone(), loaded.begin_write()))
                    .0
            };
            let banner = if crate::chunk::Banner::dye(target.block(x, y, z)?).is_some() {
                Some(target.remove_banner(pos, registry).ok()?)
            } else {
                target.remove_sign(x, y, z).ok()?;
                None
            };
            let old = target.set_block(x, y, z, new.clone()).ok()?;
            batch.removed.push(Removal {
                pos,
                old,
                old_id,
                new,
                banner,
                revision: target.block_revision(),
            });
            if pending.len() < UPDATE_LIMIT {
                pending.push((pos, ORDER.into_iter()));
            }
        }
        Some(batch)
    }

    pub(in crate::play::world) fn extra(&self) -> impl Iterator<Item = &ChunkData> {
        self.extra.values().map(|(chunk, _)| chunk)
    }

    pub(in crate::play::world) fn drops(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        loot: &crate::loot::LootTables,
        batch: &mut Vec<crate::drops::GroundItem>,
    ) -> io::Result<()> {
        for removal in &self.removed {
            let items = if let Some(item) = &removal.banner {
                vec![item.clone()]
            } else {
                loot.drops(&ground.registry, &removal.old, None)
                    .ok_or_else(|| invalid("missing sign block loot"))?
            };
            batch.extend(ground.prepare(chunks, ground::Source::Block(removal.pos), items)?);
        }
        Ok(())
    }

    pub(in crate::play::world) fn publish(&mut self, chunks: &mut Chunks) {
        for (key, (data, _token)) in self.extra.drain() {
            chunks
                .get_mut(&key)
                .expect("view pins sign")
                .replace(Arc::new(data));
        }
        for change in &self.removed {
            let loaded = chunks.get_mut(&key(change.pos)).expect("view pins sign");
            loaded
                .effects
                .level_event_data(change.pos, 2001, change.old_id);
            loaded.broadcast_at(change.pos, &change.old, &change.new, false, change.revision);
        }
    }

    pub(in crate::play::world) fn updates(&self) -> impl Iterator<Item = (Pos, u32)> + '_ {
        self.removed
            .iter()
            .map(|change| (change.pos, change.old_id))
    }
}

#[test]
#[ignore = "requires the vanilla registry and loot snapshots"]
fn support_loss_detaches_signs_once_across_anvil_seam() -> io::Result<()> {
    use crate::loot::{LootTables, VANILLA_LOOT};
    use crate::registry::VANILLA_SNAPSHOT;
    let dir = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.loot = Some(Arc::new(LootTables::load(VANILLA_LOOT)?));
    world.install_ground(dir.path(), registry, Default::default(), Default::default())?;
    let base = [-1, 65, 40];
    let top = [-1, 66, 40];
    let wall = [0, 65, 40];
    let upper = [0, 66, 40];
    let (view, _) = world.watch(key(base))?;
    let (peer, _) = world.watch(key(wall))?;
    let air = BlockState::new("minecraft:air");
    let water = BlockState::new("minecraft:water");
    let standing = |id: &str| {
        BlockState::new(id)
            .with_property("rotation", "8")
            .with_property("waterlogged", "false")
    };
    let oak = standing("minecraft:oak_sign");
    let birch = standing("minecraft:birch_sign");
    let wet = BlockState::new("minecraft:spruce_wall_sign")
        .with_property("facing", "east")
        .with_property("waterlogged", "true");
    assert!(world.set_block(&view, base, BlockState::new("minecraft:stone"))?);
    assert!(world.set_block(&view, wall, wet.clone())?);
    assert!(world.set_block(&view, top, oak.clone())?);
    assert!(world.set_block(&view, upper, birch.clone())?);
    assert!(world.set_block(&view, base, BlockState::new("minecraft:dirt"))?);
    // A busy neighbor must not leave the source or floor sign half changed.
    let token = world.call(view.center, move |chunks| {
        chunks.get_mut(&key(wall)).unwrap().begin_write()
    })?;
    assert!(!world.set_block(&view, base, air.clone())?);
    drop(token);
    assert_eq!(view.block(top), Some(oak));
    assert_eq!(view.block(wall), Some(wet));
    assert_eq!(view.block(upper), Some(birch));
    assert!(world.drops(view.center, 0).items.is_empty());
    for watcher in [&view, &peer] {
        assert_eq!(watcher.changes()?.count(), 5);
    }
    assert!(world.set_block(&view, base, air.clone())?);
    assert!(!world.set_block(&view, base, air.clone())?);
    for watcher in [&view, &peer] {
        let edits: Vec<_> = watcher.changes()?.collect();
        assert_eq!(
            edits.iter().map(|c| c.pos).collect::<Vec<_>>(),
            [base, wall, upper, top]
        );
        assert_eq!(edits[0].revision + 1, edits[3].revision);
        assert_eq!(edits[1].revision + 1, edits[2].revision);
        assert_eq!(watcher.block(wall), Some(water.clone()));
        assert!(edits.iter().all(|e| e.sign.is_none()));
    }
    let snapshot = world.drops(view.center, 0);
    let mut stacks: Vec<_> = snapshot
        .items
        .values()
        .filter_map(|o| o.item())
        .map(|i| (i.id.as_str(), i.count))
        .collect();
    stacks.sort_unstable();
    assert_eq!(
        stacks,
        [
            ("minecraft:birch_sign", 1),
            ("minecraft:oak_sign", 1),
            ("minecraft:spruce_sign", 1)
        ]
    );
    drop((view, peer));
    executor.shutdown().unwrap();
    drop(world);
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let (restored, _) = world.watch(key(base))?;
    assert_eq!(restored.block(wall), Some(water));
    for pos in [base, top, upper] {
        assert_eq!(restored.block(pos), Some(air.clone()));
    }
    for pos in [base, wall] {
        assert!(
            restored
                .chunk(key(pos))
                .unwrap()
                .block_entities()
                .map_err(io::Error::other)?
                .is_empty()
        );
    }
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn hanging_sign_does_not_depend_on_the_block_below() {
    let pos = [0, 66, 0];
    let ceiling = BlockState::new("minecraft:oak_hanging_sign");
    let wall = BlockState::new("minecraft:oak_wall_hanging_sign");
    let standing = BlockState::new("minecraft:oak_sign");
    for direction in 0..6 {
        let from = crate::redstone::offset(pos, direction);
        assert_eq!(attached(pos, &ceiling, from), Some(direction == 1));
        assert_eq!(attached(pos, &wall, from), Some(false));
        assert_eq!(attached(pos, &standing, from), Some(direction == 0));
    }
}
