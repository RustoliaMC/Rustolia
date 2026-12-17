//! Fresh normal Overworld terrain from the pinned, in-process Java 26.3 provider.
//! All IDs crossing the library boundary are local to their source registry.

mod activation;

use super::InputCache;
use crate::chunk::{ChunkData, DATA_VERSION};
use crate::chunk_wire::ChunkIds;
use crate::region::ChunkPos;
use crate::registry::RegistrySnapshot;
use crate::terrain::{CarvedVolume, GenerationHeights, SurfaceChunk};
use crabgen_engine::activation::{Column, Planner};
use crabgen_engine::{
    ChunkPos as Position, References, StartChunk, StateId, Worker, World, WorldId,
};
use crabgen_engine::{Operation, Stage, StructureMode, Support, TerrainInputs};
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const VERSION: &str = "26.3";
const HEIGHT: usize = 384;
const VOLUME: usize = HEIGHT * 256;

pub(super) type Marks = [Vec<u16>; 24];

pub(super) struct Inputs {
    pub volume: Arc<CarvedVolume>,
    pub marks: Arc<Marks>,
    pub floor: Arc<GenerationHeights>,
}

pub(super) struct Provider {
    world: World,
    owners: Option<InputCache<StartChunk>>,
    pub(super) completed_owners: AtomicU64,
    pub(super) accepted_starts: AtomicU64,
    states: Vec<u32>,
    source: Vec<Option<StateId>>,
    activation: Planner,
    biomes: Vec<u32>,
}

fn invalid(reason: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[derive(Debug)]
struct CacheFailure {
    root: std::path::PathBuf,
    source: crabgen_engine::Error,
}

impl std::fmt::Display for CacheFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CrabGen cache {}: {}", self.root.display(), self.source)
    }
}

impl std::error::Error for CacheFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

fn open_cache(root: &Path) -> io::Result<crabgen_engine::DataPack> {
    crabgen_engine::open_data(root, VERSION).map_err(|source| {
        invalid(CacheFailure {
            root: root.to_owned(),
            source,
        })
    })
}

// Run once before admitting a worker. Graph membership by itself does
// not promise an executable step. Only promotion accepts partial coverage.
fn admit(world: &World) -> io::Result<()> {
    let capabilities = world.capabilities();
    for stage in [capabilities.quart_stage(), Stage::Terrain] {
        capabilities
            .require(Operation::Stage(stage))
            .map_err(invalid)?;
    }
    match (capabilities.structures(), capabilities.terrain_inputs()) {
        (StructureMode::Enabled, TerrainInputs::FreshWithReferences) => {
            for stage in [Stage::StructureStarts, Stage::StructureReferences] {
                capabilities
                    .require(Operation::Stage(stage))
                    .map_err(invalid)?;
            }
        }
        (StructureMode::Disabled, TerrainInputs::Fresh) => {}
        _ => return Err(invalid("unexpected CrabGen terrain input requirements")),
    }
    if capabilities.support(Operation::Activation) == Support::Unsupported {
        capabilities
            .require(Operation::Activation)
            .map_err(invalid)?;
    }
    Ok(())
}

impl Provider {
    /// Do all cache reads and name resolution before scheduling any work.
    pub fn open(
        root: &Path,
        registry: &RegistrySnapshot,
        seed: i64,
        instance: u128,
        structures: bool,
    ) -> io::Result<Self> {
        let data = open_cache(root)?;
        if data.data_version() != DATA_VERSION
            || i32::try_from(registry.data_version()).ok() != Some(DATA_VERSION)
        {
            return Err(invalid(
                "expected stock Java 26.3 registry and climate reports",
            ));
        }
        let world = if structures {
            World::normal_overworld_with_structures(WorldId(instance), VERSION, seed, &data)
        } else {
            World::normal_overworld(WorldId(instance), VERSION, seed, &data)
        }
        .map_err(invalid)?;
        admit(&world)?;
        let blocks = world.blocks();
        if !blocks.is_for(&data) || blocks.state_count() != registry.block_states().len() {
            return Err(invalid("incompatible Java 26.3 block state registry"));
        }
        let mut states = Vec::with_capacity(blocks.state_count());
        let mut source = vec![None; blocks.state_count()];
        for index in 0..blocks.state_count() {
            let id = StateId::new(u16::try_from(index).map_err(invalid)?);
            let state = blocks.state(id).ok_or_else(|| invalid("missing state"))?;
            let props = state.properties().collect::<Vec<_>>();
            let host = registry
                .block_state_id(state.name(), &props)
                .ok_or_else(|| {
                    invalid(format!("unknown block state {} {props:?}", state.name()))
                })?;
            let slot = source
                .get_mut(host as usize)
                .ok_or_else(|| invalid("out of range host block state"))?;
            if slot.replace(id).is_some() {
                return Err(invalid("ambiguous host block state"));
            }
            states.push(host);
        }
        let biomes = world
            .biomes()
            .names()
            .map(|key| {
                registry
                    .id("minecraft:worldgen/biome", key)
                    .ok_or_else(|| invalid(format!("missing biome {key}")))
            })
            .collect::<io::Result<Vec<_>>>()?;
        let activation = world.activation_planner().map_err(invalid)?;
        Ok(Self {
            source,
            activation,
            world,
            owners: structures.then(|| InputCache::with_capacity(4096)),
            completed_owners: AtomicU64::new(0),
            accepted_starts: AtomicU64::new(0),
            states,
            biomes,
        })
    }

    /// Prepare a private replacement. Incomplete input or a transition
    /// outside the engine's verified subset leaves every mark pending.
    pub fn activated(
        &self,
        registry: &RegistrySnapshot,
        pos: ChunkPos,
        inputs: &HashMap<ChunkPos, Arc<ChunkData>>,
        raw_light: impl FnMut([i32; 3]) -> Option<u8>,
    ) -> io::Result<Option<ChunkData>> {
        let Some(data) = inputs.get(&pos) else {
            return Ok(None);
        };
        let (Some(marks), Some(pending)) = (data.terrain_marks(), data.terrain_tick_keys()) else {
            return Ok(None);
        };
        let read = |[x, y, z]: [i32; 3]| {
            let chunk = inputs.get(&ChunkPos::new(x >> 4, z >> 4))?;
            let host = registry.block_id(chunk.block(x, y, z)?)?;
            self.source.get(host as usize).copied().flatten()
        };
        let plan = match self.activation.transition_window(
            &[Column {
                chunk: [pos.x, pos.z],
                marks: &marks,
            }],
            read,
            |kind, at| pending.contains(&(kind, at)),
            raw_light,
        ) {
            Ok(plan) => plan,
            Err(error) if activation::deferred(&error) => return Ok(None),
            Err(error) => return Err(invalid(error)),
        };
        let mut updated = (**data).clone();
        updated.apply_terrain_transition(&plan, |id| {
            self.states.get(usize::from(id.get())).copied()
        })?;
        Ok(Some(updated))
    }

    // Resolve the complete radius-eight dependency in X-fast order. The
    // outer terrain miss holds no shard lock while requesting owner slots.
    fn references(&self, at: Position) -> io::Result<Option<References>> {
        let Some(owners) = &self.owners else {
            return Ok(None);
        };
        let mut window = Vec::with_capacity(289);
        for owner in at.start_window().map_err(invalid)? {
            let pos = ChunkPos::new(owner.0, owner.1);
            window.push(owners.get_or_init(pos, || {
                let starts = self.world.structure_starts(owner).map_err(invalid)?;
                self.accepted_starts
                    .fetch_add(starts.starts().len() as u64, Relaxed);
                self.completed_owners.fetch_add(1, Relaxed);
                Ok(starts)
            })?);
        }
        let borrowed = window.iter().map(Arc::as_ref).collect::<Vec<_>>();
        self.world
            .structure_references_if_invariant(at, &borrowed)
            .map(Some)
            .map_err(invalid)
    }

    pub fn worker(&self) -> Request<'_> {
        Request {
            provider: self,
            worker: self.world.worker(),
        }
    }

    fn convert(&self, sections: &[[crabgen_engine::BiomeId; 64]]) -> Vec<[u32; 64]> {
        sections
            .iter()
            .map(|row| row.map(|id| self.biomes[usize::from(id.index())]))
            .collect()
    }
}

/// Scratch borrowed by one host request, shared across misses in its decoration window.
pub(super) struct Request<'a> {
    provider: &'a Provider,
    worker: Worker<'a>,
}

impl Request<'_> {
    pub fn carve(&mut self, pos: ChunkPos) -> io::Result<Inputs> {
        let at = Position(pos.x, pos.z);
        let result = match self.provider.references(at)? {
            Some(references) => self.worker.fresh_terrain_with_references(at, &references),
            None => self.worker.fresh_terrain(at),
        }
        .map_err(invalid)?;
        self.convert_terrain(pos, result)
    }

    fn convert_terrain(
        &self,
        pos: ChunkPos,
        result: crabgen_engine::Terrain,
    ) -> io::Result<Inputs> {
        let chunk = result.chunk;
        if chunk.position != [pos.x, pos.z]
            || chunk.blocks.len() != VOLUME
            || chunk.updates.len() != VOLUME
            || result.quarts.sections().len() != 24
        {
            return Err(invalid("invalid CrabGen terrain dimensions"));
        }
        let mut states = Vec::with_capacity(VOLUME);
        let mut updates = Vec::with_capacity(VOLUME);
        // The engine lays out X, Z, Y from fastest to slowest. Rustolia
        // visits columns with Y fastest, X next and Z slowest.
        for column in 0..256 {
            for i in (column..VOLUME).step_by(256) {
                states.push(self.provider.states[usize::from(chunk.blocks[i].get())]);
                updates.push(chunk.updates[i]);
            }
        }
        // Heightmaps are X-fast and relative to the bottom of the
        // Overworld. Store the first available Y, including empty columns.
        let absolute = |kind| -> io::Result<[i16; 256]> {
            let mut values = [-64_i16; 256];
            for (y, &height) in values.iter_mut().zip(result.heights.get(kind).relative()) {
                if usize::from(height) > HEIGHT {
                    return Err(invalid("CrabGen generation height outside dimension"));
                }
                *y += i16::try_from(height).map_err(invalid)?;
            }
            Ok(values)
        };
        let heights = GenerationHeights {
            ocean: absolute(crabgen_engine::Kind::OceanFloor)?,
            surface: absolute(crabgen_engine::Kind::WorldSurface)?,
        };
        Ok(Inputs {
            floor: Arc::new(heights),
            volume: Arc::new(CarvedVolume {
                cells: SurfaceChunk { states, updates },
                biomes: self.provider.convert(result.quarts.sections()),
            }),
            marks: Arc::new(result.updates),
        })
    }
}

#[cfg(test)]
mod shadow;
