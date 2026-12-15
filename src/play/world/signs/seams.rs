//! Targeted support checks after a committed native edit. The
//! queue outlives views and region transfers, but never loads or pins a chunk.
mod save;
use super::*;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Pair = (ChunkPos, ChunkPos); // target chunk, support chunk
type Checks = BTreeSet<(Pos, Pos)>; // target block, support block
type Resources = (Option<Arc<crate::loot::LootTables>>, Option<time::Time>);

#[derive(Default)]
pub(in crate::play::world) struct Seams {
    changed: AtomicBool,
    active: AtomicBool,
    local: AtomicBool,
    pending: Mutex<HashMap<Pair, Checks>>,
    resources: OnceLock<Resources>,
}

pub(in crate::play::world) struct Updates<'a> {
    pub live: &'a TickWorld,
    pub ground: &'a ground::Ground,
    pub dirty: &'a Dirty,
    pub flow: Option<&'a liquid::Simulation>,
    pub power: Option<&'a circuit::Simulation>,
}

impl Seams {
    pub(in crate::play::world) fn install(&self, world: &World) {
        self.resources
            .get_or_init(|| (world.loot.clone(), world.time.clone()));
    }

    pub(in crate::play::world) fn configure(&self, world: &World, batch: &Detachments) {
        if !batch.deferred.is_empty() {
            self.install(world);
        }
    }

    // Called only on successful publication. A later replacement at the
    // pending position supersedes this particular block's missed update.
    pub(in crate::play::world) fn commit(&self, changed: Pos, batch: &mut Detachments) {
        if batch.deferred.is_empty()
            && (!self.active.load(Ordering::Acquire)
                || !self.local.load(Ordering::Acquire)
                    && [changed[0], changed[2]]
                        .iter()
                        .all(|n| !matches!(n & 15, 0 | 15)))
        {
            return;
        }
        let mut pending = self.pending.lock().unwrap();
        let mut changed_queue = false;
        for side in 0..6 {
            let from = crate::redstone::offset(changed, side);
            let pair = (key(changed), key(from));
            if let Some(group) = pending.get_mut(&pair) {
                changed_queue |= group.remove(&(changed, from));
                if group.is_empty() {
                    pending.remove(&pair);
                }
            }
        }
        for (at, from) in batch.deferred.drain(..) {
            changed_queue |= pending
                .entry((key(at), key(from)))
                .or_default()
                .insert((at, from));
        }
        if changed_queue {
            self.changed.store(true, Ordering::Release);
            self.active.store(!pending.is_empty(), Ordering::Release);
        }
    }

    pub(in crate::play::world) fn tick(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        dirty: &Dirty,
        flow: Option<&liquid::Simulation>,
        power: Option<&circuit::Simulation>,
    ) -> io::Result<()> {
        if !self.active.load(Ordering::Acquire) {
            return Ok(());
        }
        // Keep checks checkpointable while the owner revalidates the
        // snapshots. Neither taking a write token nor a busy retry completes
        // the check. Never hold the queue across owner work or callbacks.
        let mut work = {
            let pending = self.pending.lock().unwrap();
            let mut work = Vec::new();
            if pending.capacity() <= chunks.len() * 4 {
                for (&(to, from), group) in pending.iter() {
                    if chunks.contains_key(&to) && chunks.contains_key(&from) {
                        work.extend(group.iter().copied());
                    }
                }
            } else {
                for &to in chunks.keys() {
                    for (dx, dz) in [(0, 0), (0, -1), (0, 1), (-1, 0), (1, 0)] {
                        let from = ChunkPos::new(to.x + dx, to.z + dz);
                        if chunks.contains_key(&from)
                            && let Some(group) = pending.get(&(to, from))
                        {
                            work.extend(group.iter().copied());
                        }
                    }
                }
            }
            work
        };
        work.sort_unstable_by_key(|&(at, source)| (key(at), key(source), at, source));
        let updates = Updates {
            live,
            ground,
            dirty,
            flow,
            power,
        };
        for (at, source) in work {
            if self.check(chunks, &updates, at, source)? {
                let mut pending = self.pending.lock().unwrap();
                let pair = (key(at), key(source));
                if let Some(group) = pending.get_mut(&pair)
                    && group.remove(&(at, source))
                {
                    self.changed.store(true, Ordering::Release);
                    if group.is_empty() {
                        pending.remove(&pair);
                    }
                    if pending.is_empty() {
                        self.local.store(false, Ordering::Release);
                        self.active.store(false, Ordering::Release);
                    }
                }
            }
        }
        Ok(())
    }

    fn defer(&self, at: Pos, source: Pos) {
        let mut pending = self.pending.lock().unwrap();
        let pair = (key(at), key(source));
        if pending.entry(pair).or_default().insert((at, source)) {
            self.changed.store(true, Ordering::Release);
        }
        if pair.0 == pair.1 {
            self.local.store(true, Ordering::Release);
        }
        self.active.store(true, Ordering::Release);
    }

    /// A circuit or scheduled block has already committed its palette
    /// change. Only notify the faces that actually lost support.
    pub(in crate::play::world) fn lost(
        &self,
        chunks: &mut Chunks,
        updates: &Updates<'_>,
        source: Pos,
        sides: u8,
    ) -> io::Result<()> {
        for side in support::ORDER {
            if sides & (1 << side) != 0 {
                let at = crate::redstone::offset(source, side);
                if !self.check(chunks, updates, at, source)? {
                    self.defer(at, source);
                }
            }
        }
        Ok(())
    }

    // True means the exact pair is resolved (including repair, replacement
    // or an opaque target). Only temporarily unavailable pairs stay queued.
    fn check(
        &self,
        chunks: &mut Chunks,
        updates: &Updates<'_>,
        at @ [x, y, z]: Pos,
        source @ [sx, sy, sz]: Pos,
    ) -> io::Result<bool> {
        let to = key(at);
        let from = key(source);
        let Some(target) = chunks.get(&to) else {
            return Ok(false);
        };
        if target.copied || chunks[&from].copied {
            return Ok(true);
        }
        let snapshot = target.chunk.read().unwrap().clone();
        if !snapshot
            .block(x, y, z)
            .is_some_and(|s| support::attached(at, s, source) == Some(true))
        {
            return Ok(true);
        }
        let ground = updates.ground;
        let registry = ground.registry.as_ref();
        let support = chunks[&from].chunk.read().unwrap().clone();
        let Some(block) = support.block(sx, sy, sz) else {
            return Ok(true);
        };
        let Some(metadata) = registry.chunk_metadata(block) else {
            return Ok(true);
        };
        let Some(side) = (0..6).find(|&d| crate::redstone::offset(source, d) == at) else {
            return Ok(true);
        };
        let supported = if side == 0 {
            metadata.center_support_faces & 1 != 0
        } else {
            solid(registry, updates.flow, block)
        };
        if supported {
            return Ok(true);
        }
        // The whole possible cascade must be on this owner and free of
        // outstanding write tokens. Recheck both snapshots after a retry.
        if !target.editable
            || !chunks[&from].editable
            || grid(to).any(|key| {
                chunks.get(&key).is_some_and(|loaded| {
                    loaded.writing.strong_count() != 0 || !updates.live.owns(key)
                })
            })
        {
            return Ok(false);
        }
        let mut edited = (*snapshot).clone();
        let Some(mut batch) = Detachments::walk(
            chunks,
            to,
            &mut edited,
            source,
            1 << side,
            registry,
            updates.flow,
        ) else {
            // An opaque sign in this chain must protect the whole batch.
            return Ok(true);
        };
        let (loot, time) = self
            .resources
            .get()
            .expect("sign queue configured before publication");
        let mut drops = Vec::new();
        if time.as_ref().is_none_or(|t| t.rules().block_drops) {
            let Some(loot) = loot else { return Ok(false) };
            batch.drops(chunks, ground, loot, &mut drops)?;
        }
        chunks.get_mut(&to).unwrap().replace(Arc::new(edited));
        batch.publish(chunks);
        self.commit(at, &mut batch);
        for (pos, _) in batch.updates() {
            updates.dirty.mark(key(pos), &chunks[&key(pos)]);
        }
        if !drops.is_empty() {
            ground.publish(drops);
        }
        if let Some(flow) = updates.flow {
            for (pos, _) in batch.updates() {
                flow.notify(chunks, ground, pos)?;
            }
        }
        if let Some(power) = updates.power {
            for (pos, old) in batch.updates() {
                power.notify(chunks, ground, pos, Some(old))?;
            }
        }
        Ok(true)
    }
}

#[test]
#[ignore = "requires the vanilla registry and loot snapshots"]
fn support_loss_detaches_after_unseen_sign_chunk_returns() -> io::Result<()> {
    use crate::loot::{LootTables, VANILLA_LOOT};
    use crate::registry::VANILLA_SNAPSHOT;

    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::new(80.).unwrap())?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    world.registry = Some(registry.clone());
    world.loot = Some(Arc::new(LootTables::load(VANILLA_LOOT)?));
    world.install_ground(dir.path(), registry, Default::default(), Default::default())?;
    let origin = ChunkPos::new(0, 2);
    let (left, _) = world.watch(ChunkPos::new(-3, 2))?;
    let stone = BlockState::new("minecraft:stone");
    let air = BlockState::new("minecraft:air");
    let wall = BlockState::new("minecraft:oak_wall_sign")
        .with_property("facing", "east")
        .with_property("waterlogged", "true");
    let hanging = BlockState::new("minecraft:birch_wall_hanging_sign")
        .with_property("facing", "north")
        .with_property("waterlogged", "false");
    let top = [0, 69, 40];
    let below = [0, 67, 40];
    let root = [0, 68, 40];
    {
        let (both, _) = world.watch(origin)?;
        for z in [40, 42, 44, 46] {
            assert!(world.set_block(&both, [-1, 68, z], stone.clone())?);
            let sign = if z == 46 { &hanging } else { &wall };
            assert!(world.set_block(&both, [0, 68, z], sign.clone())?);
        }
        let standing = BlockState::new("minecraft:spruce_sign")
            .with_property("rotation", "8")
            .with_property("waterlogged", "false");
        assert!(world.set_block(&both, top, standing)?);
        let chained = BlockState::new("minecraft:acacia_hanging_sign")
            .with_property("rotation", "0")
            .with_property("attached", "false")
            .with_property("waterlogged", "false");
        assert!(world.set_block(&both, below, chained)?);
        // An unrelated command-placed floating sign must not be swept up.
        assert!(world.set_block(&both, [0, 68, 41], wall.clone())?);
    }
    assert!(world.call(left.center, move |chunks| !chunks.contains_key(&origin))?);
    for z in [40, 42, 44, 46] {
        assert!(world.set_block(&left, [-1, 68, z], air.clone())?);
    }
    // One support was already repaired before visibility returned.
    assert!(world.set_block(&left, [-1, 68, 42], stone)?);
    let guard = world.call(left.center, |chunks| {
        chunks.get_mut(&ChunkPos::new(-1, 2)).unwrap().begin_write()
    })?;
    let (view, _) = world.watch(origin)?;
    world.call(origin, |_| ())?;
    assert_eq!(view.block(root), Some(wall.clone()));
    assert!(world.drops(origin, 0).items.is_empty());
    // A new block at the exact target must supersede the deferred check.
    let replacement = BlockState::new("minecraft:bamboo_wall_sign")
        .with_property("facing", "east")
        .with_property("waterlogged", "false");
    assert!(world.set_block(&view, [0, 68, 44], replacement.clone())?);
    let _ = view.changes()?.count();
    drop(guard);
    for _ in 0..3 {
        world.call(origin, |_| ())?;
    }
    let edits: Vec<_> = view.changes()?.map(|e| e.pos).collect();
    assert_eq!(edits, [root, below, top]);
    let snapshot = world.drops(origin, 0);
    let mut items: Vec<_> = snapshot
        .items
        .values()
        .filter_map(|v| v.item())
        .map(|i| (i.id.as_str(), i.count))
        .collect();
    items.sort_unstable();
    assert_eq!(
        items,
        [
            ("minecraft:acacia_hanging_sign", 1),
            ("minecraft:oak_sign", 1),
            ("minecraft:spruce_sign", 1),
        ]
    );
    world.save_chunks()?;
    drop((left, view));
    executor.shutdown().unwrap();
    drop(world);

    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let (saved, _) = world.watch(origin)?;
    assert_eq!(saved.block(root), Some(BlockState::new("minecraft:water")));
    assert_eq!(saved.block(top), Some(air.clone()));
    assert_eq!(saved.block(below), Some(air));
    assert_eq!(saved.block([0, 68, 41]), Some(wall.clone()));
    assert_eq!(saved.block([0, 68, 42]), Some(wall));
    assert_eq!(saved.block([0, 68, 44]), Some(replacement));
    assert_eq!(saved.block([0, 68, 46]), Some(hanging));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry and loot snapshots"]
fn opened_trapdoors_and_scheduled_thaw_detach_only_supported_signs() -> io::Result<()> {
    use crate::loot::{LootTables, VANILLA_LOOT};
    use crate::play::{CENTER, PlaySettings, Roster};
    use crate::registry::VANILLA_SNAPSHOT;

    let dir = tempfile::tempdir()?;
    let (mut world, executor) = World::open(dir.path(), TickRate::default())?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    world.registry = Some(registry.clone());
    world.loot = Some(Arc::new(LootTables::load(VANILLA_LOOT)?));
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    world.install_circuit(false, 1_000_000, None);
    let roster = Roster::default();
    world.install_mobs(
        dir.path(),
        registry,
        roster.entities(),
        &PlaySettings::default(),
        false,
    )?;
    let (view, _) = world.watch(CENTER)?;
    let clock = world.live.control(CENTER).unwrap();
    clock.post(crate::tick::Action::Pause).unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;
    assert!(clock.is_frozen());

    let hanging = BlockState::new("minecraft:oak_hanging_sign")
        .with_property("attached", "false")
        .with_property("rotation", "0")
        .with_property("waterlogged", "false");
    let air = BlockState::new("minecraft:air");
    for (x, material) in [
        (40, "minecraft:oak_trapdoor"),
        (44, "minecraft:iron_trapdoor"),
    ] {
        let at = [x, 68, 40];
        let below = [x, 67, 40];
        let trapdoor = BlockState::new(material)
            .with_property("facing", "north")
            .with_property("half", "bottom")
            .with_property("open", "false")
            .with_property("powered", "false")
            .with_property("waterlogged", "false");
        assert!(world.set_block(&view, at, trapdoor)?);
        assert!(world.set_block(&view, below, hanging.clone())?);
        if x == 40 {
            assert_eq!(
                world.use_switch(&view, at, &view.block(at).unwrap(), 1, 0.)?,
                SwitchUse::Consumed
            );
        } else {
            assert!(world.set_block(
                &view,
                [x + 1, 68, 40],
                BlockState::new("minecraft:redstone_block")
            )?);
        }
        let open = view.block(at).unwrap();
        assert!(open.property("open").is_some_and(|v| *v == "true"));
        assert_eq!(view.block(below), Some(air.clone()));
    }

    // The last ice age melts under block light, in the live scheduled
    // callback. One wall sign depends on it across the chunk boundary.
    let at = [47, 68, 43];
    let wall = [48, 68, 43];
    let above = [47, 69, 43];
    let ice = "minecraft:frosted_ice";
    assert!(world.set_block(&view, [47, 68, 44], BlockState::new("minecraft:glowstone"))?);
    assert!(world.set_block(&view, at, BlockState::new(ice).with_property("age", "3"))?);
    assert!(
        world.set_block(
            &view,
            wall,
            BlockState::new("minecraft:spruce_wall_sign")
                .with_property("facing", "east")
                .with_property("waterlogged", "false")
        )?
    );
    assert!(
        world.set_block(
            &view,
            above,
            BlockState::new("minecraft:birch_sign")
                .with_property("rotation", "0")
                .with_property("waterlogged", "false")
        )?
    );
    let ground = world.ground.clone();
    let power = world.circuit.clone();
    let mobs = world.mobs.clone();
    world.call(CENTER, move |chunks| {
        farming::Scheduled {
            sim: mobs.get().unwrap(),
            flow: None,
        }
        .run(
            chunks,
            ground.get().unwrap(),
            power.get().unwrap(),
            std::iter::once((at, ice)),
        )
    })??;
    assert_eq!(
        view.block(at),
        Some(BlockState::new("minecraft:water").with_property("level", "0"))
    );
    assert_eq!(view.block(wall), Some(air.clone()));
    assert_eq!(view.block(above), Some(air));
    let snapshot = world.drops(CENTER, 0);
    let mut items: Vec<_> = snapshot
        .items
        .values()
        .filter_map(|obj| obj.item())
        .map(|item| (item.id.as_str(), item.count))
        .collect();
    items.sort_unstable();
    assert_eq!(
        items,
        [
            ("minecraft:birch_sign", 1),
            ("minecraft:oak_hanging_sign", 1),
            ("minecraft:oak_hanging_sign", 1),
            ("minecraft:spruce_sign", 1),
        ]
    );
    executor.shutdown().unwrap();
    Ok(())
}
