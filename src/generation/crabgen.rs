//! Fresh normal Overworld terrain from the pinned, in-process Java 26.3 provider.
//! All IDs crossing the library boundary are local to their source registry.

use crate::chunk::{ChunkData, DATA_VERSION};
use crate::chunk_wire::ChunkIds;
use crate::region::ChunkPos;
use crate::registry::RegistrySnapshot;
use crate::terrain::{CarvedVolume, SurfaceChunk};
use crabgen_engine::activation_263::Rules;
use crabgen_engine::{ChunkPos as Position, DataPack, StateId, Worker, World, WorldId};
use std::collections::HashMap;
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
    pub floor: Arc<[i16; 256]>,
}

pub(super) struct Provider {
    world: World,
    states: Vec<u32>,
    source: Vec<Option<StateId>>,
    activation: Rules,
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
        let activation = Rules::load(blocks).map_err(invalid)?;
        Ok(Self {
            source,
            activation,
            world,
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
    ) -> Option<ChunkData> {
        let data = inputs.get(&pos)?;
        let marks = data.terrain_marks()?;
        let pending = data.terrain_tick_keys()?;
        let read = |[x, y, z]: [i32; 3]| {
            let chunk = inputs.get(&ChunkPos::new(x >> 4, z >> 4))?;
            let host = registry.block_id(chunk.block(x, y, z)?)?;
            self.source.get(host as usize).copied().flatten()
        };
        let plan = self
            .activation
            .transition_with_light(
                [pos.x, pos.z],
                &marks,
                read,
                |kind, at| pending.contains(&(kind, at)),
                raw_light,
            )
            .ok()?;
        let mut updated = (**data).clone();
        updated
            .apply_terrain_transition(&plan, |id| self.states.get(usize::from(id.get())).copied())
            .ok()?;
        Some(updated)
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
        // Heightmaps are X-fast and relative to the bottom of the
        // Overworld. Store the first available Y, including empty columns.
        let floor = result
            .heights
            .get(crabgen_engine::Kind::OceanFloor)
            .relative();
        let mut absolute = [-64_i16; 256];
        for (y, &height) in absolute.iter_mut().zip(floor) {
            if usize::from(height) > HEIGHT {
                return Err(invalid("CrabGen ocean floor outside dimension"));
            }
            *y += i16::try_from(height).map_err(invalid)?;
        }
        Ok(Inputs {
            floor: Arc::new(absolute),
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
