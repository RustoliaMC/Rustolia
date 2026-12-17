//! Resolve terrain marks off the owner on a complete fresh neighborhood.
//! Each result is local to one chunk. Interior bubble columns have the
//! same light and height predicates as the water they replace. Mushroom
//! removals use raw light from the same immutable neighborhood. No visible
//! client or adjacent chunk sees a partial installation.

use super::{Activation, ChunkData, ChunkPos, Chunks, Dirty, World, save};
use std::{collections::HashMap, sync::Arc};

type Images = HashMap<ChunkPos, Arc<ChunkData>>;

#[derive(Default)]
pub(super) struct Batch {
    sources: Images,
    replacements: Images,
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
    ) -> Self {
        if !world.in_place_java()
            || !matches!(
                activation,
                Activation::View { generate: true } | Activation::Forced
            )
            || world.fluid_post_processing.is_some()
        {
            return Self::default();
        }
        let Some(generator) = world
            .save
            .generator()
            .filter(|g| g.crabgen_metrics().is_some())
        else {
            return Self::default();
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
        let mut replacements = Images::new();
        // Raw sky and block light reach at most 14 blocks horizontally.
        // Every required image is rechecked in the target's 3x3 read set.
        let mut light = super::point_light::Light::for_level(None, true);
        for pos in neighbors(center) {
            if neighbors(pos).all(|p| sources.contains_key(&p))
                && let Some(updated) = generator.activated_terrain(pos, &sources, |registry, at| {
                    let (sky, block) = light.sample(&sources, registry, at).ok()?;
                    Some(sky.max(block))
                })
            {
                replacements.insert(pos, Arc::new(updated));
            }
        }
        Self {
            sources,
            replacements,
        }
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
    pub(super) fn install(mut self, chunks: &Chunks, dirty: &Dirty) {
        if self.replacements.is_empty() {
            return;
        }
        self.sources.retain(|pos, original| {
            chunks.get(pos).is_some_and(|loaded| {
                loaded.editable
                    && loaded.writing.strong_count() == 0
                    && loaded.liquid.is_none()
                    && loaded.circuit.registration.is_none()
                    && loaded
                        .chunk
                        .read()
                        .is_ok_and(|current| Arc::ptr_eq(&current, original))
            })
        });
        for (pos, updated) in self.replacements {
            if neighbors(pos).all(|p| self.sources.contains_key(&p))
                && let Some(loaded) = chunks.get(&pos)
            {
                let Ok(mut image) = loaded.chunk.write() else {
                    continue;
                };
                *image = updated;
                drop(image);
                dirty.mark(pos, loaded);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{play::CENTER, tick::TickRate};

    #[test]
    fn revalidate_all_neighbors_before_replacing_any_image() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let (world, executor) = World::open(root.path(), TickRate::default())?;
        let (_view, _) = world.watch(CENTER)?;
        world.commit(CENTER, |chunks| {
            let dirty = Dirty::default();
            let adjacent = ChunkPos::new(CENTER.x + 1, CENTER.z);
            let edge = ChunkPos::new(CENTER.x - 1, CENTER.z);
            let snapshot = |pos: ChunkPos| chunks[&pos].chunk.read().unwrap().clone();
            let batch = || Batch {
                sources: super::super::grid(CENTER)
                    .map(|pos| (pos, snapshot(pos)))
                    .collect(),
                replacements: [CENTER, adjacent]
                    .map(|pos| (pos, Arc::new((*snapshot(pos)).clone())))
                    .into(),
            };

            let before = snapshot(CENTER);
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

            let all = batch();
            let expected = all.replacements.clone();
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
