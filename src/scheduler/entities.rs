//! Entity jobs travel with the entity. The region clock is never substituted
//! for an entity's task clock, even across an inactive or in-flight owner.
use super::*;
use crate::entity::{
    EntityAction, EntityHandle, EntityId, EntityList, EntityQueue, EntityTickList,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ENTITY: AtomicU64 = AtomicU64::new(1);

struct Entry {
    queue: EntityQueue,
    player: Option<Arc<RegionSamples>>,
}

impl Entry {
    fn clear_sample(&self) {
        if let Some(player) = &self.player {
            player.take();
        }
    }
}

#[derive(Default)]
pub(super) struct Entities {
    jobs: EntityList<Entry>,
    active: Option<EntityTickList>,
    snapshot: Vec<EntityId>,
    pub(super) players: usize,
}

impl Entities {
    fn insert(&mut self, entry: Entry) {
        entry.queue.register_to(self.active.get_or_insert_default());
        self.players += usize::from(entry.player.is_some());
        self.jobs.insert(entry.queue.id(), entry);
    }

    pub(super) fn merge(&mut self, source: Self) {
        // RegionizedWorldData re-registers schedulers in allEntities order.
        for entry in source.jobs.into_values() {
            self.insert(entry);
        }
    }

    pub(super) fn split(self, regions: &Regionizer) -> HashMap<RegionId, Self> {
        let mut children = HashMap::<_, Self>::new();
        for entity in self.jobs.into_values() {
            entity.clear_sample();
            let owner = regions
                .owner(entity.queue.chunk())
                .expect("entity holds its chunk");
            children.entry(owner).or_default().insert(entity);
        }
        children
    }

    pub(super) fn clear_samples(&self) {
        for entity in self.jobs.values() {
            entity.clear_sample();
        }
    }

    pub(super) fn publish(&self, sample: RegionMetrics) {
        for player in self
            .jobs
            .values()
            .filter_map(|entity| entity.player.as_ref())
        {
            if player.subscribed() {
                player.publish(sample);
            }
        }
    }

    pub(super) fn subscribed(&self) -> bool {
        self.players > 0
            && self.jobs.values().any(|entity| {
                entity
                    .player
                    .as_ref()
                    .is_some_and(|player| player.subscribed())
            })
    }

    pub(super) fn tick(&mut self, tick: Tick, results: &mut TickResults) -> u64 {
        let Some(active) = &self.active else { return 0 };
        let mut players_ns = 0;
        // A callback may register another idle scheduler during this pass.
        // That scheduler only participates in the next snapshot.
        active.snapshot(&mut self.snapshot);
        for &id in &self.snapshot {
            let entity = self.jobs.get_mut(&id).unwrap();
            let player_start = entity.player.as_ref().map(|_| Instant::now());
            let action = entity.queue.run_due(tick);
            if let Some(start) = player_start {
                players_ns += start.elapsed().as_nanos() as u64;
            }
            if !matches!(action, EntityAction::Stay) {
                results.entities.push((id, action));
            }
        }
        players_ns
    }
}

impl Scheduler {
    /// Attach an entity scheduler at a chunk, keeping that chunk resident
    /// until transfer or retirement. Capacity applies to this entity alone.
    pub fn spawn_entity(&mut self, chunk: ChunkPos, capacity: NonZeroUsize) -> EntityHandle {
        self.spawn_at(chunk, capacity, None)
    }

    pub(super) fn spawn_at(
        &mut self,
        chunk: ChunkPos,
        capacity: NonZeroUsize,
        player: Option<Arc<RegionSamples>>,
    ) -> EntityHandle {
        let id = NEXT_ENTITY.fetch_add(1, Ordering::Relaxed);
        let entity = EntityQueue::new(id, chunk, capacity.get());
        let handle = entity.handle();
        self.attach(Entry {
            queue: entity,
            player,
        });
        handle
    }

    fn attach(&mut self, entity: Entry) {
        let chunk = entity.queue.chunk();
        self.hold(chunk, chunks::ENTITY_HOLD);
        let owner = self.regions.owner(chunk).unwrap();
        let target = match self.in_flight.get_mut(&owner) {
            Some(active) => &mut active.entities,
            None => &mut self.handles.get_mut(&owner).unwrap().entities,
        };
        target.insert(entity);
    }

    /// Both dispatchers are locked. If the source worker is still running,
    /// leave its handle intact and wait for release outside these locks.
    pub(super) fn handoff_player(
        &mut self,
        to: &mut Self,
        detached: &crate::entity::DetachedEntity,
        target: ChunkPos,
    ) -> std::io::Result<Option<RegionId>> {
        let old = detached.chunk();
        let missing = || std::io::Error::other("detached player is not on this owner");
        let from = self.regions.owner(old).ok_or_else(missing)?;
        if self.in_flight.contains_key(&from) {
            return Ok(None);
        }
        let entities = &mut self.handles.get_mut(&from).ok_or_else(missing)?.entities;
        let id = detached.id();
        let entry = entities.jobs.get_mut(&id).ok_or_else(missing)?;
        if entry.player.is_none() || !detached.relocate(&mut entry.queue, target) {
            return Err(missing());
        }
        // No fallible work after reassignment. The destination acquires
        // its own entity hold even if the chunk coordinates are unchanged.
        let entry = entities.jobs.remove(&id).unwrap();
        entities.players -= 1;
        entry.clear_sample();
        to.attach(entry);
        self.unhold(old, chunks::ENTITY_HOLD);
        Ok(Some(to.regions.owner(target).unwrap()))
    }

    /// Call only after returning the source handle. The target may be ticking,
    /// transient, newly created, or the source region itself.
    pub(super) fn transfer_entities(
        &mut self,
        from: RegionId,
        actions: Vec<(EntityId, EntityAction)>,
    ) {
        for (id, action) in actions {
            let entities = &mut self.handles.get_mut(&from).unwrap().entities;
            if let EntityAction::Move(chunk) = action
                && self.regions.owner(chunk) == Some(from)
            {
                // Moving inside this owner keeps both reference list slots.
                let entry = entities.jobs.get_mut(&id).unwrap();
                let old = entry.queue.chunk();
                entry.queue.relocate(chunk);
                self.hold(chunk, chunks::ENTITY_HOLD);
                self.unhold(old, chunks::ENTITY_HOLD);
                continue;
            }
            let mut entity = entities.jobs.remove(&id).unwrap();
            entities.players -= usize::from(entity.player.is_some());
            let old = entity.queue.chunk();
            match action {
                EntityAction::Move(chunk) => {
                    entity.clear_sample();
                    entity.queue.relocate(chunk);
                    // Acquire the new hold first, including on same-chunk moves.
                    self.attach(entity);
                }
                // The owner has already run all retirement callbacks unlocked.
                EntityAction::Retire => {}
                EntityAction::Stay => unreachable!(),
            }
            self.unhold(old, chunks::ENTITY_HOLD);
        }
    }
}
