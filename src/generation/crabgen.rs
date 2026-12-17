//! Fresh normal Overworld terrain from the pinned, in-process Java 26.3 provider.
//! All IDs crossing the library boundary are local to their source registry.

use crate::chunk::DATA_VERSION;
use crate::region::ChunkPos;
use crate::registry::RegistrySnapshot;
use crate::terrain::{CarvedVolume, SurfaceChunk};
use crabgen_engine::{ChunkPos as Position, DataPack, StateId, Worker, World, WorldId};
use std::io;
use std::path::Path;
use std::sync::Arc;

const VERSION: &str = "26.3";
const HEIGHT: usize = 384;
const VOLUME: usize = HEIGHT * 256;

pub(super) type Marks = [Vec<u16>; 24];

pub(super) struct Inputs {
    pub volume: Arc<CarvedVolume>,
    pub marks: Arc<Marks>,
}

pub(super) struct Provider {
    world: World,
    states: Vec<u32>,
    biomes: Vec<u32>,
}

fn invalid(reason: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

impl Provider {
    /// Do all cache reads and name resolution before scheduling any work.
    pub fn open(
        root: &Path,
        registry: &RegistrySnapshot,
        seed: i64,
        instance: u128,
    ) -> io::Result<Self> {
        let data = DataPack::open_for(root, VERSION)
            .map_err(|e| invalid(format!("CrabGen cache {}: {e}", root.display())))?;
        if data.data_version() != DATA_VERSION
            || i32::try_from(registry.data_version()).ok() != Some(DATA_VERSION)
            || !data.has_reports()
        {
            return Err(invalid(
                "expected stock Java 26.3 registry and climate reports",
            ));
        }
        let world =
            World::normal_overworld(WorldId(instance), VERSION, seed, &data).map_err(invalid)?;
        let blocks = world.blocks();
        if !blocks.is_for(&data) || blocks.state_count() != registry.block_states().len() {
            return Err(invalid("incompatible Java 26.3 block state registry"));
        }
        let mut states = Vec::with_capacity(blocks.state_count());
        for index in 0..blocks.state_count() {
            let id = StateId::new(u16::try_from(index).map_err(invalid)?);
            let state = blocks.state(id).ok_or_else(|| invalid("missing state"))?;
            let props = state.properties().collect::<Vec<_>>();
            let host = registry
                .block_state_id(state.name(), &props)
                .ok_or_else(|| {
                    invalid(format!("unknown block state {} {props:?}", state.name()))
                })?;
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
        Ok(Self {
            world,
            states,
            biomes,
        })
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
        let result = self
            .worker
            .fresh_terrain(Position(pos.x, pos.z))
            .map_err(invalid)?;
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
        Ok(Inputs {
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
