//! A farm action may publish hundreds of blocks before its caller can
//! poll again. Keep the existing bounded inbox, sharing ordered runs
//! between viewers of the same window. Individual edits still go directly.
use super::*;
use std::cell::Cell;

const MESSAGES: usize = 512;
const PER_MESSAGE: usize = 64;

pub(super) enum Message {
    Single(Change),
    Batch(Arc<[Change]>),
}

pub(super) struct Inbox {
    messages: mpsc::Receiver<Message>,
    // A caller that stops iterating must not discard the rest of a batch.
    pending: Cell<Option<(Arc<[Change]>, usize)>>,
}

pub(super) fn channel() -> (mpsc::SyncSender<Message>, Inbox) {
    let (sender, messages) = mpsc::sync_channel(MESSAGES);
    let inbox = Inbox {
        messages,
        pending: Cell::new(None),
    };
    (sender, inbox)
}

impl Inbox {
    pub(super) fn changes(&self) -> impl Iterator<Item = Change> + '_ {
        std::iter::from_fn(|| {
            let (batch, index) = match self.pending.take() {
                Some(cursor) => cursor,
                None => match self.messages.try_recv().ok()? {
                    Message::Single(change) => return Some(change),
                    Message::Batch(batch) => (batch, 0),
                },
            };
            let change = batch[index].clone();
            if index + 1 < batch.len() {
                self.pending.set(Some((batch, index + 1)));
            }
            Some(change)
        })
    }
}

impl Subscribers {
    fn send(&self, message: impl Fn() -> Message) {
        self.0.lock().unwrap().retain(|watch| {
            let Some(watch) = watch.upgrade() else {
                return false;
            };
            if watch.updates.try_send(message()).is_err() {
                watch.overflow.store(true, Ordering::Release);
                return false;
            }
            true
        });
    }
}

struct Pending {
    subscribers: Arc<Subscribers>,
    changes: Vec<Change>,
}

impl Pending {
    fn send(&mut self) {
        if !self.changes.is_empty() {
            let batch: Arc<[Change]> = std::mem::take(&mut self.changes).into();
            self.subscribers.send(|| Message::Batch(batch.clone()));
        }
    }
}

#[derive(Default)]
pub(super) struct Publication {
    known_shape: bool,
    limit: usize,
    // Each loaded chunk lists exactly the windows that see it. Key by
    // window identity, holding its Arc until the last partial run is sent.
    groups: HashMap<*const Subscribers, Pending>,
}

impl Publication {
    pub(super) fn new(edits: usize) -> Self {
        Self {
            limit: edits.min(PER_MESSAGE),
            known_shape: false,
            groups: HashMap::new(),
        }
    }

    /// One large command must leave room for later neighbor updates in
    /// the same bounded subscriber inbox.
    pub(super) fn bulk(edits: usize, strict: bool) -> Self {
        Self {
            limit: edits.div_ceil(32).clamp(PER_MESSAGE, 4096).min(edits),
            known_shape: strict,
            groups: HashMap::new(),
        }
    }

    /// UPDATE_CLIENTS | UPDATE_KNOWN_SHAPE, as used by portal interiors.
    /// Publish the same client and lighting changes without queuing farm
    /// support updates on neighboring blocks.
    pub(super) fn known_shape(edits: usize) -> Self {
        Self {
            known_shape: true,
            ..Self::new(edits)
        }
    }

    pub(super) fn push(
        &mut self,
        loaded: &mut Loaded,
        pos: [i32; 3],
        old: &BlockState,
        state: &BlockState,
        fizz: bool,
        revision: u64,
    ) {
        if old.name() != state.name() && crate::chunk::brush::is_brushable(old) {
            loaded.brushing.remove(&pos);
        }
        if crate::chunk::Campfire::block(state) || crate::chunk::Campfire::block(old) {
            loaded.campfires = None;
        }
        if old.name() != state.name()
            && (*old.name() == "minecraft:potent_sulfur"
                || *state.name() == "minecraft:potent_sulfur")
        {
            loaded.circuit.sulfur_changed();
        }
        if old.name() != state.name() && (circuit::sensor(old) || circuit::sensor(state)) {
            loaded.circuit.invalidate_sensors();
        }
        if old.name() != state.name()
            && (*old.name() == crate::chunk::DAYLIGHT || *state.name() == crate::chunk::DAYLIGHT)
        {
            loaded.circuit.detector_change();
        }
        if old.name() != state.name()
            && (*old.name() == crate::chunk::CONDUIT || *state.name() == crate::chunk::CONDUIT)
        {
            loaded
                .circuit
                .conduit_change(pos, *state.name() == crate::chunk::CONDUIT);
        }
        if old.name() != state.name()
            && (*old.name() == crate::chunk::BEACON || *state.name() == crate::chunk::BEACON)
            && loaded
                .circuit
                .beacon_change(pos, *state.name() == crate::chunk::BEACON)
            && let Some(id) = loaded
                .registry
                .as_ref()
                .and_then(|r| r.id("minecraft:sound_event", "minecraft:block.beacon.deactivate"))
        {
            loaded.effects.block_sound(pos, id, 1., 1., None);
        }
        if loaded.circuit.observed && old.name() != state.name() {
            loaded.circuit.plate_change(old, state);
        }
        if !self.known_shape && !loaded.copied && loaded.editable && old != state {
            loaded.farm.notify(pos, old, state);
        }
        let (relight, block_entity) = loaded
            .registry
            .as_ref()
            .and_then(|registry| {
                let before = registry.chunk_metadata(old)?;
                let after = registry.chunk_metadata(state)?;
                Some((!before.same_light(after), after.has_block_entity))
            })
            .unwrap_or((true, false));
        if relight {
            loaded.chunk.light.fetch_add(1, Ordering::Release);
        }
        if old != state
            && (*old.name() == crate::chunk::heart::ID || *state.name() == crate::chunk::heart::ID)
        {
            loaded.hearts.invalidate();
        }
        if old != state && !loaded.sign_editors.is_empty() {
            loaded.sign_editors.remove(&pos);
        }
        // Capture text at the same revision as the block. Reading the
        // current chunk during socket flush can race a break and re-place.
        let sign = if block_entity
            && crate::chunk::Sign::entity_id(&state.name().to_string_lossy()).is_some()
        {
            let [x, y, z] = pos;
            loaded
                .chunk
                .read()
                .unwrap()
                .sign(x, y, z)
                .ok()
                .map(Arc::new)
        } else {
            None
        };
        let banner = if block_entity && crate::chunk::Banner::dye(state).is_some() {
            loaded
                .chunk
                .read()
                .unwrap()
                .banner_at(pos)
                .ok()
                .flatten()
                .map(Arc::new)
        } else {
            None
        };
        // Block-entity-only edits must capture the client tag at the
        // same revision as the block packet. Never expose the saved tag.
        let entity_tag = if !block_entity {
            None
        } else if sign.is_none()
            && let Some(kind) = crate::chunk::Sign::entity_id(&state.name().to_string_lossy())
        {
            loaded
                .chunk
                .read()
                .unwrap()
                .sign_client_tag(pos, kind)
                .ok()
                .map(|tag| (kind, crate::nbt::Tag::Compound(tag)))
        } else if crate::chunk::skull(state) {
            loaded
                .chunk
                .read()
                .unwrap()
                .skull_update(pos)
                .map(|tag| ("minecraft:skull", tag))
        } else if crate::chunk::Campfire::block(state) {
            loaded.registry.as_ref().and_then(|registry| {
                loaded
                    .chunk
                    .read()
                    .unwrap()
                    .campfire(pos, registry)
                    .ok()
                    .map(|fire| (crate::chunk::Campfire::ID, fire.update()))
            })
        } else if crate::chunk::WoodenShelf::block(state) {
            loaded.registry.as_ref().and_then(|registry| {
                loaded
                    .chunk
                    .read()
                    .unwrap()
                    .wooden_shelf(pos, registry)
                    .ok()
                    .map(|shelf| (crate::chunk::WoodenShelf::ID, shelf.update()))
            })
        } else if *state.name() == crate::chunk::pot::ID {
            loaded
                .chunk
                .read()
                .unwrap()
                .pot_update(pos)
                .map(|tag| (crate::chunk::pot::ID, tag))
        } else if crate::chunk::brush::is_brushable(state) {
            let direction = loaded.brushing.get(&pos).map(|p| p.face());
            loaded
                .chunk
                .read()
                .unwrap()
                .brushable(pos)
                .ok()
                .map(|data| (crate::chunk::brush::ID, data.update(direction)))
        } else if *state.name() == crate::chunk::heart::ID {
            loaded
                .chunk
                .read()
                .unwrap()
                .heart_update(pos)
                .ok()
                .map(|tag| (crate::chunk::heart::ID, tag))
        } else if *state.name() == crate::chunk::BEACON {
            loaded
                .chunk
                .read()
                .unwrap()
                .beacon_update(pos)
                .ok()
                .map(|tag| (crate::chunk::BEACON, tag))
        } else if *state.name() == "minecraft:end_gateway" {
            loaded
                .chunk
                .read()
                .unwrap()
                .gateway_update(pos)
                .ok()
                .map(|tag| ("minecraft:end_gateway", tag))
        } else if *state.name() == "minecraft:spawner" {
            loaded
                .chunk
                .read()
                .unwrap()
                .spawner(pos)
                .ok()
                .and_then(|spawner| spawner.update_tag())
                .map(|tag| ("minecraft:mob_spawner", tag))
        } else {
            loaded.chunk.read().unwrap().operator_update(pos, state)
        }
        .map(Arc::new);
        let change = || Change {
            entity_tag: entity_tag.clone(),
            revision,
            sign: sign.clone(),
            banner: banner.clone(),
            pos,
            state: state.clone(),
            fizz,
            relight,
        };
        loaded.watchers.retain(|group| {
            let Some(subscribers) = group.upgrade() else {
                return false;
            };
            if let Some(tile) = &subscribers.1 {
                tile.changed(&change());
            } else if self.limit <= 1 {
                subscribers.send(|| Message::Single(change()));
            } else if !subscribers.0.lock().unwrap().is_empty() {
                // A forced or pearl-only holder has no packet consumers.
                let pending = self
                    .groups
                    .entry(Arc::as_ptr(&subscribers))
                    .or_insert_with(|| Pending {
                        subscribers,
                        changes: Vec::new(),
                    });
                if pending.changes.is_empty() {
                    pending.changes.reserve(self.limit);
                }
                pending.changes.push(change());
                if pending.changes.len() == self.limit {
                    pending.send();
                }
            }
            true
        });
    }

    pub(super) fn finish(self) {
        for mut pending in self.groups.into_values() {
            pending.send();
        }
    }
}

#[test]
fn large_publication_keeps_owner_order_and_only_visible_changes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::new(100.).unwrap())?;
    let (actor, _) = world.watch(CENTER)?;
    let (peer, _) = world.watch(CENTER)?;
    let (edge, _) = world.watch(ChunkPos::new(5, 2))?;
    // Both halves exceed a single subscriber's old 512-edit limit. Neither
    // the full view nor the eastern overlap ends on a batch boundary.
    let expected = world.call(CENTER, |chunks| {
        let keys = [CENTER, ChunkPos::new(3, 2)];
        let mut snapshots = keys.map(|key| chunks[&key].chunk.read().unwrap().clone());
        let leaves = BlockState::new("minecraft:spruce_leaves").with_property("distance", "1");
        let mut edits = Vec::new();
        for i in 0..1157 {
            let pos @ [x, y, z] = [47 + i % 2, 64 + i / 32, 32 + (i / 2) % 16];
            let chunk = Arc::make_mut(&mut snapshots[(i % 2) as usize]);
            let old = chunk.set_block(x, y, z, leaves.clone()).unwrap();
            edits.push((chunk.pos(), pos, old, chunk.block_revision()));
        }
        for chunk in snapshots {
            chunks.get_mut(&chunk.pos()).unwrap().replace(chunk);
        }
        let mut publication = Publication::new(edits.len());
        for (key, pos, old, revision) in &edits {
            let loaded = chunks.get_mut(key).unwrap();
            publication.push(loaded, *pos, old, &leaves, false, *revision);
        }
        publication.finish();
        edits
            .into_iter()
            .map(|(_, pos, _, rev)| (pos, rev))
            .collect::<Vec<_>>()
    })?;
    for view in [&actor, &peer, &edge] {
        let first = view.changes()?.next().unwrap();
        let got = std::iter::once(first)
            .chain(view.changes()?)
            .map(|change| {
                assert_eq!(view.block(change.pos).as_ref(), Some(&change.state));
                (change.pos, change.revision)
            })
            .collect::<Vec<_>>();
        let visible = expected
            .iter()
            .copied()
            .filter(|(pos, _)| view.center == CENTER || pos[0] == 48)
            .collect::<Vec<_>>();
        assert_eq!(got, visible);
        assert_eq!(view.changes()?.count(), 0);
    }
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn overflow_resubscribes_before_snapshot_and_delivers_later_revisions() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let (mut view, _) = world.watch(CENTER)?;
    let pos = [CENTER.x * 16, 70, CENTER.z * 16];
    let stone = BlockState::new("minecraft:stone");
    let air = BlockState::new("minecraft:air");
    for i in 0..=MESSAGES {
        let state = if i % 2 == 0 { &stone } else { &air };
        world.edit(&view, pos, Some(state.clone()))?;
    }

    assert!(view.resubscribe_blocks());
    let snapshot = view.chunk(CENTER).unwrap();
    assert_eq!(snapshot.block(pos[0], pos[1], pos[2]), Some(&stone));
    assert_eq!(view.block_changes().count(), 0);
    world.edit(&view, pos, Some(air.clone()))?;
    assert!(!view.resubscribe_blocks());
    let changes = view.block_changes().collect::<Vec<_>>();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].state, air);
    assert_eq!(changes[0].revision, snapshot.block_revision() + 1);
    executor.shutdown().unwrap();
    Ok(())
}
