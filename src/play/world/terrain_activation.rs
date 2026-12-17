//! Resolve terrain marks off the owner on a complete fresh neighborhood.
//! Fresh columns linked by callbacks commit together. Bubble columns have the
//! same light and height predicates as the water they replace. Mushroom
//! removals use raw light from the same immutable neighborhood. No visible
//! client or adjacent chunk sees a partial installation.

use super::{Activation, ChunkData, ChunkPos, Chunks, Dirty, World, save};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

type Images = HashMap<ChunkPos, Arc<ChunkData>>;

#[derive(Default)]
pub(super) struct Batch {
    sources: Images,
    retained: HashMap<ChunkPos, Weak<super::Snapshot>>,
    replacements: Images,
    fresh: Vec<Vec<Arc<ChunkData>>>,
}

fn neighbors(center: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (-1..=1).flat_map(move |dz| (-1..=1).map(move |dx| ChunkPos::new(center.x + dx, center.z + dz)))
}

impl Batch {
    pub(super) fn prepare(
        world: &World,
        center: ChunkPos,
        activation: Activation,
        prepared: &[save::Prepared],
    ) -> std::io::Result<Self> {
        if !world.in_place_java()
            || !matches!(
                activation,
                Activation::View { generate: true } | Activation::Forced
            )
            || world.fluid_post_processing.is_some()
        {
            return Ok(Self::default());
        }
        let Some(generator) = world
            .save
            .generator()
            .filter(|g| g.crabgen_metrics().is_some())
        else {
            return Ok(Self::default());
        };
        let sources: Images = prepared
            .iter()
            .filter(|entry| {
                entry.generated
                    && entry.editable
                    && entry.data.has_live_blocks()
                    && entry.data.block_revision() == 0
            })
            .map(|entry| (entry.data.pos(), entry.data.clone()))
            .collect();
        Self::plan(generator, center, sources, HashMap::new())
    }

    /// A concurrent send tile can beat a prepared fringe image to publication.
    /// Once the view owns its full window, use the actual winners for a
    /// second, queue-only plan. No lock spans the computation or owner call.
    pub(super) fn promote(
        world: &World,
        center: ChunkPos,
        visible: &HashMap<ChunkPos, super::Published>,
    ) -> std::io::Result<()> {
        if !world.in_place_java() || world.fluid_post_processing.is_some() {
            return Ok(());
        }
        let Some(generator) = world
            .save
            .generator()
            .filter(|g| g.crabgen_metrics().is_some())
        else {
            return Ok(());
        };
        // A send tile may publish light between planning and the owner turn.
        // Rebuild from the new images once, off-owner. Further churn defers
        // activation. A successful target has lost its fresh-image identity
        // and cannot receive a second queue on the retry.
        for _ in 0..2 {
            let mut sources = Images::new();
            let mut retained = HashMap::new();
            for (&pos, publication) in visible {
                if let Ok(image) = publication.read()
                    && image.has_live_blocks()
                {
                    sources.insert(pos, Arc::clone(&image));
                    retained.insert(pos, Arc::downgrade(publication));
                }
            }
            let batch = Self::plan(generator, center, sources, retained)?;
            if batch.replacements.is_empty() {
                break;
            }
            let dirty = world.dirty.clone();
            let changed = world.call(center, move |chunks| batch.install(chunks, &dirty))?;
            if !changed {
                break;
            }
        }
        Ok(())
    }

    fn plan(
        generator: &crate::generation::Generator,
        center: ChunkPos,
        sources: Images,
        retained: HashMap<ChunkPos, Weak<super::Snapshot>>,
    ) -> std::io::Result<Self> {
        let mut replacements = Images::new();
        // Raw sky and block light reach at most 14 blocks horizontally.
        // Every required image is rechecked in the target's 3x3 read set.
        let mut light = super::point_light::Light::for_level(None, true);
        if retained.is_empty() {
            let eligible: Vec<_> = neighbors(center)
                .filter(|&p| neighbors(p).all(|q| sources.contains_key(&q)))
                .collect();
            let fresh = generator.fresh_activation(&eligible, &sources, |registry, at| {
                let (sky, block) = light.sample(&sources, registry, at).ok()?;
                Some(sky.max(block))
            })?;
            return Ok(Self {
                sources,
                retained,
                replacements,
                fresh,
            });
        }
        for pos in neighbors(center) {
            if let Some(held) = retained.get(&pos) {
                let Some(publication) = held.upgrade() else {
                    continue;
                };
                if publication.fresh_terrain.as_ptr() != Arc::as_ptr(&sources[&pos]) {
                    continue;
                }
            }
            if neighbors(pos).all(|p| sources.contains_key(&p))
                && let Some(updated) =
                    generator.activated_terrain(pos, &sources, |registry, at| {
                        let (sky, block) = light.sample(&sources, registry, at).ok()?;
                        Some(sky.max(block))
                    })?
            {
                // A previously visible state change also needs a client
                // update. Queue-only activation leaves every block intact.
                if !retained.contains_key(&pos) || updated.block_revision() == 0 {
                    replacements.insert(pos, Arc::new(updated));
                }
            }
        }
        Ok(Self {
            sources,
            retained,
            replacements,
            fresh: Vec::new(),
        })
    }

    /// Called before resume removes any dormant queues. Even a revision-zero
    /// snapshot may represent an older view or a dirty, unsaved publication.
    pub(super) fn exclude_retained(&mut self, chunks: &Chunks) {
        self.sources.retain(|&pos, _| !chunks.retained(pos));
    }

    pub(super) fn reused(&mut self, pos: ChunkPos) {
        self.sources.remove(&pos);
    }

    /// One owner turn and one existing Dirty publication guard. Validate
    /// every read set before replacing the first image, since they overlap.
    /// Return true if an unchanged holder acquired a different image in
    /// the read set of a retained target. Never install from the stale set.
    pub(super) fn install(mut self, chunks: &mut Chunks, dirty: &Dirty) -> bool {
        if self.replacements.is_empty() && self.fresh.is_empty() {
            return false;
        }
        let mut changed = false;
        self.sources.retain(|pos, original| {
            chunks.get(pos).is_some_and(|loaded| {
                loaded.editable
                    && loaded.writing.strong_count() == 0
                    && self.retained.get(pos).map_or_else(
                        || loaded.liquid.is_none() && loaded.circuit.registration.is_none(),
                        |held| held.as_ptr() == Arc::as_ptr(&loaded.chunk),
                    )
                    && loaded.chunk.read().is_ok_and(|current| {
                        if Arc::ptr_eq(&current, original) {
                            return true;
                        }
                        if self.retained.contains_key(pos)
                            && neighbors(*pos).any(|p| self.replacements.contains_key(&p))
                        {
                            changed = true;
                        }
                        false
                    })
            })
        });
        for group in self.fresh {
            install_fresh(chunks, dirty, &self.sources, group);
        }
        for (pos, updated) in self.replacements {
            if neighbors(pos).all(|p| self.sources.contains_key(&p))
                && let Some(loaded) = chunks.get_mut(&pos)
            {
                let retained = self.retained.contains_key(&pos);
                if retained
                    && (loaded.chunk.fresh_terrain.as_ptr() != Arc::as_ptr(&self.sources[&pos])
                        || updated.block_revision() != 0
                        || dirty.pending(pos).is_some()
                        || !loaded.circuit.before_terrain_activation()
                        || loaded
                            .liquid
                            .as_ref()
                            .is_some_and(|q| !q.before_terrain_activation()))
                {
                    continue;
                }
                let Ok(mut image) = loaded.chunk.write() else {
                    continue;
                };
                if !Arc::ptr_eq(&image, &self.sources[&pos]) {
                    continue;
                }
                *image = updated;
                drop(image);
                if retained {
                    // The idle liquid cache may have read the old saved list.
                    // Rebuild it from this replacement before first unpack.
                    loaded.liquid = None;
                }
                dirty.mark(pos, loaded);
            }
        }
        changed
    }
}

/// Only new, unpublished images are eligible. Acquire every destination in
/// traversal order without waiting, then validate again before the first swap.
/// An alias, unavailable guard or stale read leaves the whole group untouched.
fn install_fresh(chunks: &Chunks, dirty: &Dirty, sources: &Images, group: Vec<Arc<ChunkData>>) {
    let mut guards = Vec::with_capacity(group.len());
    for image in &group {
        let pos = image.pos();
        if !neighbors(pos).all(|p| sources.contains_key(&p)) {
            return;
        }
        let Some(loaded) = chunks.get(&pos) else {
            return;
        };
        let Ok(guard) = loaded.chunk.try_write() else {
            return;
        };
        if !Arc::ptr_eq(&guard, &sources[&pos]) {
            return;
        }
        guards.push(guard);
    }
    for (guard, updated) in guards.iter_mut().zip(&group) {
        **guard = Arc::clone(updated);
    }
    drop(guards);
    for image in group {
        let pos = image.pos();
        dirty.mark(pos, &chunks[&pos]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{play::CENTER, tick::TickRate};

    #[test]
    fn retained_queue_activation_requires_the_original_idle_publication() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let (world, executor) = World::open(root.path(), TickRate::default())?;
        let (_view, _) = world.watch(CENTER)?;
        world.commit(CENTER, |chunks| {
            let before = chunks[&CENTER].chunk.read().unwrap().clone();
            let original = chunks[&CENTER].chunk.clone();
            let mut fresh = super::super::Snapshot::new(before.clone());
            fresh.fresh_terrain = Arc::downgrade(&before);
            let publication = Arc::new(fresh);
            let loaded = chunks.get_mut(&CENTER).unwrap();
            loaded.chunk = publication.clone();
            let old_blocks = std::mem::take(&mut loaded.circuit);
            let old_liquid = loaded.liquid.take();
            let sources: Images = neighbors(CENTER)
                .map(|pos| (pos, chunks[&pos].chunk.read().unwrap().clone()))
                .collect();
            let held: HashMap<_, _> = neighbors(CENTER)
                .map(|pos| (pos, Arc::downgrade(&chunks[&pos].chunk)))
                .collect();
            let updated = Arc::new((*before).clone());
            let batch = || Batch {
                fresh: Vec::new(),
                sources: sources.clone(),
                retained: held.clone(),
                replacements: [(CENTER, updated.clone())].into(),
            };
            let dirty = Dirty::default();
            let unchanged = || assert!(Arc::ptr_eq(&publication.read().unwrap(), &before));

            let mut stale = batch();
            let east = ChunkPos::new(CENTER.x + 1, CENTER.z);
            stale.retained.insert(east, Arc::downgrade(&original));
            assert!(!stale.install(chunks, &dirty));
            unchanged();

            // Same holder and same block states, but the adjacent stream
            // published a new image between planning and installation.
            let east_holder = chunks[&east].chunk.clone();
            let earlier = sources[&east].clone();
            let newer = Arc::new((*earlier).clone());
            *east_holder.write().unwrap() = newer.clone();
            assert!(batch().install(chunks, &dirty));
            unchanged();
            let mut retry = batch();
            retry.sources.insert(east, newer);
            let retry_dirty = Dirty::default();
            assert!(!retry.install(chunks, &retry_dirty));
            assert!(Arc::ptr_eq(&publication.read().unwrap(), &updated));
            assert!(retry_dirty.pending(CENTER).is_some());
            *east_holder.write().unwrap() = earlier;
            *publication.write().unwrap() = before.clone();

            let writer = chunks.get_mut(&CENTER).unwrap().begin_write();
            batch().install(chunks, &dirty);
            unchanged();
            drop(writer);
            let unsaved = Dirty::default();
            unsaved.mark(CENTER, &chunks[&CENTER]);
            batch().install(chunks, &unsaved);
            unchanged();
            chunks.get_mut(&CENTER).unwrap().circuit.registration = Some(4);
            batch().install(chunks, &dirty);
            unchanged();
            let loaded = chunks.get_mut(&CENTER).unwrap();
            loaded.circuit.registration = None;
            loaded.liquid = Some(Default::default());
            loaded.liquid.as_mut().unwrap().registration = Some(5);
            batch().install(chunks, &dirty);
            unchanged();
            assert!(dirty.pending(CENTER).is_none());

            chunks.get_mut(&CENTER).unwrap().liquid = Some(Default::default());
            batch().install(chunks, &dirty);
            assert!(Arc::ptr_eq(&publication.read().unwrap(), &updated));
            assert!(Arc::ptr_eq(&dirty.pending(CENTER).unwrap(), &publication));
            assert!(chunks[&CENTER].liquid.is_none());
            let loaded = chunks.get_mut(&CENTER).unwrap();
            loaded.circuit = old_blocks;
            loaded.liquid = old_liquid;
            loaded.chunk = original;
        })?;
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    fn revalidate_all_neighbors_before_replacing_any_image() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let (world, executor) = World::open(root.path(), TickRate::default())?;
        let (_view, _) = world.watch(CENTER)?;
        world.commit(CENTER, |chunks| {
            let dirty = Dirty::default();
            let adjacent = ChunkPos::new(CENTER.x + 1, CENTER.z);
            let edge = ChunkPos::new(CENTER.x - 1, CENTER.z);
            let holders: HashMap<_, _> = super::super::grid(CENTER)
                .map(|pos| (pos, chunks[&pos].chunk.clone()))
                .collect();
            let snapshot = |pos: ChunkPos| holders[&pos].read().unwrap().clone();
            let batch = || Batch {
                fresh: Vec::new(),
                retained: HashMap::new(),
                sources: super::super::grid(CENTER)
                    .map(|pos| (pos, snapshot(pos)))
                    .collect(),
                replacements: [CENTER, adjacent]
                    .map(|pos| (pos, Arc::new((*snapshot(pos)).clone())))
                    .into(),
            };

            let before = snapshot(CENTER);
            // Two linked columns, including a queued tick on the receiver,
            // must not install separately even when only one input is stale.
            let linked = || {
                let mut b = batch();
                b.fresh.push(
                    [CENTER, adjacent]
                        .map(|p| b.replacements.remove(&p).unwrap())
                        .to_vec(),
                );
                b
            };
            let mut stale_group = linked();
            stale_group.reused(edge);
            let other_before = snapshot(adjacent);
            stale_group.install(chunks, &dirty);
            assert!(Arc::ptr_eq(&snapshot(CENTER), &before));
            assert!(Arc::ptr_eq(&snapshot(adjacent), &other_before));
            assert!(dirty.pending(CENTER).is_none() && dirty.pending(adjacent).is_none());

            let blocked = linked();
            let busy = holders[&adjacent].read().unwrap();
            blocked.install(chunks, &dirty);
            drop(busy);
            assert!(Arc::ptr_eq(&snapshot(CENTER), &before));
            assert!(Arc::ptr_eq(&snapshot(adjacent), &other_before));
            assert!(dirty.pending(CENTER).is_none() && dirty.pending(adjacent).is_none());

            let mut retained = batch();
            retained.exclude_retained(chunks);
            retained.install(chunks, &dirty);
            assert!(dirty.pending(CENTER).is_none());

            let mut reused = batch();
            reused.reused(CENTER);
            reused.install(chunks, &dirty);
            assert!(dirty.pending(adjacent).is_none());

            let mut stale = batch();
            stale
                .sources
                .insert(edge, Arc::new((*snapshot(edge)).clone()));
            let expected = stale.replacements[&adjacent].clone();
            stale.install(chunks, &dirty);
            assert!(Arc::ptr_eq(&snapshot(CENTER), &before));
            assert!(dirty.pending(CENTER).is_none());
            assert!(Arc::ptr_eq(&snapshot(adjacent), &expected));

            let all = linked();
            let expected: Images = all.fresh[0]
                .iter()
                .map(|image| (image.pos(), image.clone()))
                .collect();
            all.install(chunks, &dirty);
            for (pos, target) in expected {
                assert!(Arc::ptr_eq(&snapshot(pos), &target));
                assert!(Arc::ptr_eq(
                    &chunks[&pos].chunk,
                    &dirty.pending(pos).unwrap()
                ));
            }
        })?;
        executor.shutdown().unwrap();
        Ok(())
    }
}

#[cfg(test)]
mod commit_guard;
