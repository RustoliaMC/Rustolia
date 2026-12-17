//! Bridge eligible, fresh terrain windows to the host's existing decoration workers.

use super::crabgen::{Inputs, Provider};
use super::{Decoration, Generator, InputCache, Stage};
use crate::assets_path::resolve;
use crate::chunk::ChunkData;
use crate::climate::BiomePreset;
use crate::region::ChunkPos;
use crate::registry::VANILLA_SNAPSHOT;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Per-provider activity since binding. Each field is sampled independently.
/// Counts include speculative and support work, regardless of publication.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TerrainMetrics {
    /// Fresh start owner computations, including empty owner chunks.
    pub structure_owners: u64,
    /// Accepted structure starts across all completed owner computations.
    pub structure_starts: u64,
    /// Successful terrain computations, including cache fills for neighbors.
    pub terrain_inputs: u64,
    /// Ordered terrain post-processing entries with duplicates, before decoration.
    pub ordered_marks: u64,
    /// Target chunks successfully returned to the host by the decorator.
    pub decorated_chunks: u64,
    /// Cache misses currently computing a terrain input.
    pub active_workers: u64,
    /// Maximum number of simultaneous terrain computations.
    pub peak_workers: u64,
}

#[derive(Default)]
struct Counters {
    inputs: AtomicU64,
    marks: AtomicU64,
    decorated: AtomicU64,
    active: AtomicU64,
    peak: AtomicU64,
}

struct InFlight<'a>(&'a AtomicU64);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

impl Counters {
    fn compute(&self, build: impl FnOnce() -> io::Result<Inputs>) -> io::Result<Inputs> {
        let workers = self.active.fetch_add(1, Relaxed) + 1;
        let _guard = InFlight(&self.active);
        self.peak.fetch_max(workers, Relaxed);
        let input = build()?;
        let marks = input.marks.iter().map(Vec::len).sum::<usize>();
        self.marks.fetch_add(marks as u64, Relaxed);
        self.inputs.fetch_add(1, Relaxed);
        Ok(input)
    }
}

pub(super) struct LiveTerrain {
    provider: Provider,
    counters: Counters,
    // Do not share these pristine inputs with blended or other legacy requests.
    cache: InputCache<Inputs>,
}

impl Generator {
    /// Promote only pristine generated terrain here. A stored preview uses
    /// the same stage label but retains its original block entity payloads.
    pub(crate) fn generate_fresh_preview(&self, pos: ChunkPos) -> io::Result<ChunkData> {
        let mut chunk = self.generate(pos)?;
        chunk
            .prepare_preview(self.stage())
            .map_err(io::Error::other)?;
        if self.live.is_some() {
            chunk.mark_generated_block_entities_live(&self.registry);
        }
        Ok(chunk)
    }

    /// A group includes all columns touched by a chain of callbacks.
    /// Retained, already visible targets stay on the queue-only path.
    pub(crate) fn fresh_activation(
        &self,
        targets: &[ChunkPos],
        inputs: &HashMap<ChunkPos, Arc<ChunkData>>,
        mut sample: impl FnMut(&crate::registry::RegistrySnapshot, [i32; 3]) -> Option<u8>,
    ) -> io::Result<Vec<Vec<Arc<ChunkData>>>> {
        let Some(live) = &self.live else {
            return Ok(Vec::new());
        };
        live.provider
            .fresh_activation(&self.registry, targets, inputs, |at| {
                sample(&self.registry, at)
            })
    }

    pub(crate) fn activated_terrain(
        &self,
        pos: ChunkPos,
        inputs: &HashMap<ChunkPos, Arc<ChunkData>>,
        mut sample: impl FnMut(&crate::registry::RegistrySnapshot, [i32; 3]) -> Option<u8>,
    ) -> io::Result<Option<ChunkData>> {
        let Some(live) = &self.live else {
            return Ok(None);
        };
        live.provider
            .activated(&self.registry, pos, inputs, |at| sample(&self.registry, at))
    }
}

impl LiveTerrain {
    pub fn bind(host: &Generator) -> io::Result<Option<Box<Self>>> {
        if !matches!(host.stage, Stage::BiomeFeatures | Stage::TrialChambers)
            || host.preset != BiomePreset::Overworld
            || host.flat.is_some()
            || host.custom.is_some()
        {
            return Ok(None);
        }
        let path = std::env::var_os("CRABGEN_DATA_263")
            .map(PathBuf::from)
            .unwrap_or_else(|| resolve(VANILLA_SNAPSHOT).with_file_name("crabgen-26.3"));
        // Instance identity is for validating inputs only. The world seed is
        // the sole source of generation randomness.
        let mut identity = [0; 16];
        getrandom::fill(&mut identity).map_err(io::Error::other)?;
        let provider = Provider::open(
            &path,
            &host.registry,
            host.seed,
            u128::from_le_bytes(identity),
            host.stage == Stage::TrialChambers,
        )?;
        Ok(Some(Box::new(Self {
            provider,
            counters: Counters::default(),
            cache: InputCache::default(),
        })))
    }

    pub fn metrics(&self) -> TerrainMetrics {
        TerrainMetrics {
            structure_owners: self.provider.completed_owners.load(Relaxed),
            structure_starts: self.provider.accepted_starts.load(Relaxed),
            terrain_inputs: self.counters.inputs.load(Relaxed),
            ordered_marks: self.counters.marks.load(Relaxed),
            decorated_chunks: self.counters.decorated.load(Relaxed),
            active_workers: self.counters.active.load(Relaxed),
            peak_workers: self.counters.peak.load(Relaxed),
        }
    }

    pub fn ready_biome(&self, pos: ChunkPos, section: usize, cell: usize) -> Option<u32> {
        let input = self.cache.ready(pos)?;
        input.volume.biomes.get(section)?.get(cell).copied()
    }

    /// Run on the caller's thread. Every tile contains at most nine outputs.
    /// Capture the ordered lists while the immutable input is held, so
    /// eviction between replay and conversion cannot detach a target's marks.
    pub fn generate(
        &self,
        host: &Generator,
        nw: ChunkPos,
        size: [usize; 2],
    ) -> io::Result<Vec<ChunkData>> {
        let mut worker = None;
        let mut marks = HashMap::with_capacity(size[0] * size[1]);
        let load = |x: i32, z: i32| {
            let pos = ChunkPos::new(x, z);
            let input = self.cache.get_or_init(pos, || {
                self.counters.compute(|| {
                    worker
                        .get_or_insert_with(|| self.provider.worker())
                        .carve(pos)
                })
            })?;
            if (0..size[0] as i32).contains(&(x - nw.x))
                && (0..size[1] as i32).contains(&(z - nw.z))
            {
                marks.insert(pos, Arc::clone(&input.marks));
            }
            Ok((Arc::clone(&input.volume), Arc::clone(&input.floor)))
        };
        let targets = match &host.decoration {
            Decoration::Features(features) => features
                .decorate_crabgen_rect(nw, size, load, &host.registry, host.sampler.inner())?
                .into_iter()
                .map(|(volume, nests)| (volume, nests, None))
                .collect::<Vec<_>>(),
            Decoration::Structures(features, _) => {
                let plan = host
                    .decoration_plan()
                    .ok_or_else(|| io::Error::other("missing host structure plan"))?;
                features
                    .decorate_crabgen_structure_rect(
                        nw,
                        size,
                        load,
                        &plan,
                        host.sampler.inner(),
                        &host.registry,
                        host.structure_profile(),
                    )?
                    .into_iter()
                    .map(|(volume, nests, structures)| (volume, nests, Some(structures)))
                    .collect::<Vec<_>>()
            }
            _ => return Err(io::Error::other("missing Overworld biome decorator")),
        };
        if targets.len() != size[0] * size[1] || marks.len() != targets.len() {
            return Err(io::Error::other("incomplete CrabGen terrain window"));
        }
        let chunks = targets
            .into_iter()
            .enumerate()
            .map(|(i, (mut volume, nests, structures))| {
                let pos = ChunkPos::new(nw.x + (i % size[0]) as i32, nw.z + (i / size[0]) as i32);
                let ordered = marks
                    .remove(&pos)
                    .ok_or_else(|| io::Error::other("missing terrain updates"))?;
                volume.prepend_terrain_updates(
                    pos,
                    host.sampler.settings().min_y >> 4,
                    &ordered,
                )?;
                host.finish_decoration(pos, volume, nests, structures.as_ref())
            })
            .collect::<io::Result<Vec<_>>>()?;
        self.counters
            .decorated
            .fetch_add(chunks.len() as u64, Relaxed);
        Ok(chunks)
    }
}
