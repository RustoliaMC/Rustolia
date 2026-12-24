//! Share completed terrain across player movement, simulation, portal and
//! send loaders. The generator's own cache stops at carving. This one
//! covers decoration, structures and the final validated chunk snapshot.
use super::*;
use crate::generation::{SHARDS, chunk_cache_shard};
use crate::worldgen_density::blending::Blender;
use std::sync::OnceLock;

const CAPACITY_PER_SHARD: usize = 1024 / SHARDS;
type Build = Arc<OnceLock<io::Result<Arc<ChunkData>>>>;

#[derive(Default)]
struct Cache {
    ready: Lru<ChunkPos, Arc<ChunkData>>,
    building: HashMap<ChunkPos, Build>,
}

#[derive(Default)]
pub(super) struct LoadCache {
    pristine: [Mutex<Cache>; SHARDS],
    pub(super) readers: RegionReaders,
    pub(super) phases: Option<Arc<crate::scheduler::profiler::TickPhaseTracker>>,
}

impl LoadCache {
    // read_columns may hold region-file locks. Never wait for work here.
    pub(super) fn ready(&self, pos: ChunkPos) -> Option<Arc<ChunkData>> {
        let shard = &self.pristine[chunk_cache_shard(pos)];
        let mut cache = if TickWorld::is_worker() {
            shard.try_lock().ok()?
        } else {
            shard.lock().unwrap()
        };
        cache.ready.get(pos).cloned()
    }

    pub(super) fn preload(
        &self,
        generator: &Generator,
        positions: &[ChunkPos],
        workers: usize,
    ) -> io::Result<()> {
        if workers <= 1 {
            return Ok(());
        }
        let missing = positions
            .iter()
            .copied()
            .filter(|&pos| self.ready(pos).is_none())
            .collect::<Vec<_>>();
        generator.preload_live_terrain(&missing, workers)
    }

    pub(super) fn generate(
        &self,
        generator: &Generator,
        pos: ChunkPos,
        blender: Option<&Blender>,
    ) -> io::Result<Arc<ChunkData>> {
        let generate = || {
            let mut chunk = match blender {
                Some(blender) => generator.generate_blended_on_worker(pos, blender)?,
                None => generator.generate_on_worker(pos)?,
            };
            chunk
                .prepare_preview(generator.stage())
                .map_err(io::Error::other)?;
            let sections = generator.custom_dimension().map_or_else(
                || generator.dimension().section_range(),
                |custom| {
                    let ty = &custom.dimension_type;
                    ty.min_y / 16..(ty.min_y + ty.height) / 16
                },
            );
            Save::validate_sections(&chunk, false, sections)?;
            if let Some(phases) = &self.phases {
                phases.generated();
            }
            Ok(Arc::new(chunk))
        };
        // The position alone cannot identify a blend against a disk snapshot.
        if blender.is_some() {
            generate()
        } else {
            self.get_or_generate(pos, generate)
        }
    }

    fn get_or_generate(
        &self,
        pos: ChunkPos,
        generate: impl FnOnce() -> io::Result<Arc<ChunkData>>,
    ) -> io::Result<Arc<ChunkData>> {
        let shard = &self.pristine[chunk_cache_shard(pos)];
        let build = {
            let mut cache = shard.lock().unwrap();
            if let Some(chunk) = cache.ready.get(pos) {
                return Ok(chunk.clone());
            }
            Arc::clone(cache.building.entry(pos).or_default())
        };
        let result = build.get_or_init(generate);
        shard.lock().unwrap().finish(pos, &build, result);
        result
            .as_ref()
            .cloned()
            .map_err(|error| io::Error::new(error.kind(), error.to_string()))
    }
}

impl Cache {
    fn finish(&mut self, pos: ChunkPos, build: &Build, result: &io::Result<Arc<ChunkData>>) {
        // A late waiter must not remove or reinsert a replacement build.
        if self
            .building
            .get(&pos)
            .is_some_and(|current| Arc::ptr_eq(current, build))
        {
            self.building.remove(&pos);
            if let Ok(chunk) = result {
                self.ready.insert(pos, chunk.clone(), CAPACITY_PER_SHARD);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn pristine_cache_deduplicates_concurrent_overlapping_requests() {
        const WORKERS: usize = 16;
        const KEYS: usize = 32;
        let cache = LoadCache::default();
        let starts: [AtomicUsize; KEYS] = std::array::from_fn(|_| AtomicUsize::new(0));
        let barrier = Barrier::new(WORKERS);
        let position = |index: usize| ChunkPos::new(index as i32 - 16, -3);
        std::thread::scope(|scope| {
            let mut jobs = Vec::new();
            for worker in 0..WORKERS {
                let (cache, starts, barrier) = (&cache, &starts, &barrier);
                jobs.push(scope.spawn(move || {
                    let mut all_ready = true;
                    for round in 0..KEYS {
                        let index = if round < KEYS / 2 {
                            round
                        } else {
                            KEYS / 2 + (round + worker) % (KEYS / 2)
                        };
                        let pos = position(index);
                        barrier.wait();
                        all_ready &= cache
                            .get_or_generate(pos, || {
                                starts[index].fetch_add(1, Ordering::Relaxed);
                                std::thread::yield_now();
                                Ok(Arc::new(storage::flat_chunk(pos)))
                            })
                            .is_ok_and(|chunk: Arc<ChunkData>| {
                                chunk.pos() == pos
                                    && cache
                                        .ready(pos)
                                        .is_some_and(|ready| Arc::ptr_eq(&chunk, &ready))
                            });
                    }
                    all_ready
                }));
            }
            for job in jobs {
                assert!(job.join().unwrap());
            }
        });
        for count in starts {
            assert_eq!(count.into_inner(), 1);
        }
        for shard in cache.pristine {
            let shard = shard.into_inner().unwrap();
            assert!(shard.building.is_empty());
            assert_eq!(shard.ready.entries.len(), KEYS / SHARDS);
        }
    }

    #[test]
    fn pristine_cache_late_waiter_preserves_replacement_after_eviction() {
        let cache = LoadCache::default();
        let pos = ChunkPos::new(0, 0);
        let initial = Arc::new(storage::flat_chunk(pos));
        let old: Build = Arc::new(OnceLock::from(Ok(Arc::clone(&initial))));
        let shard = &cache.pristine[chunk_cache_shard(pos)];
        {
            let mut shard = shard.lock().unwrap();
            shard.building.insert(pos, Arc::clone(&old));
            shard.finish(pos, &old, old.get().unwrap());
        }
        let other_pos = ChunkPos::new(1, 0);
        let other = cache
            .get_or_generate(other_pos, || Ok(Arc::new(storage::flat_chunk(other_pos))))
            .unwrap();
        for i in 1..=CAPACITY_PER_SHARD {
            let collision = ChunkPos::new((i * SHARDS) as i32, 0);
            cache
                .get_or_generate(collision, || Ok(Arc::new(storage::flat_chunk(collision))))
                .unwrap();
        }
        assert!(cache.ready(pos).is_none());
        assert!(Arc::ptr_eq(&other, &cache.ready(other_pos).unwrap()));

        let replacement: Build = Arc::new(OnceLock::new());
        let mut shard = shard.lock().unwrap();
        shard.building.insert(pos, Arc::clone(&replacement));
        shard.finish(pos, &old, old.get().unwrap());
        assert!(Arc::ptr_eq(&replacement, &shard.building[&pos]));
        assert!(shard.ready.get(pos).is_none());
    }
}
