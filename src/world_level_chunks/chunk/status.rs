//! Chunk generation and loading status dependencies.

use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ChunkStatus {
    Empty,
    StructureStarts,
    StructureReferences,
    Biomes,
    Terrain,
    Features,
    InitializeLight,
    Light,
    Spawn,
    Full,
}

impl ChunkStatus {
    pub const ALL: [Self; 10] = [
        Self::Empty,
        Self::StructureStarts,
        Self::StructureReferences,
        Self::Biomes,
        Self::Terrain,
        Self::Features,
        Self::InitializeLight,
        Self::Light,
        Self::Spawn,
        Self::Full,
    ];

    pub const fn parent(self) -> Self {
        Self::ALL[(self as usize).saturating_sub(1)]
    }
    pub const fn chunk_type(self) -> ChunkType {
        match self {
            Self::Full => ChunkType::LevelChunk,
            _ => ChunkType::ProtoChunk,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChunkType {
    ProtoChunk,
    LevelChunk,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChunkDependencies(Vec<ChunkStatus>);

impl ChunkDependencies {
    pub fn new(by_radius: Vec<ChunkStatus>) -> Self {
        Self(by_radius)
    }
    pub fn as_list(&self) -> &[ChunkStatus] {
        &self.0
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn radius(&self) -> usize {
        self.len().saturating_sub(1)
    }
    pub fn get(&self, distance: usize) -> Option<ChunkStatus> {
        self.0.get(distance).copied()
    }

    pub fn radius_of(&self, status: ChunkStatus) -> Option<usize> {
        if status > *self.0.first()? {
            return None;
        }
        self.0.iter().rposition(|&dependency| dependency >= status)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChunkStatusTask {
    PassThrough,
    GenerateStructureStarts,
    LoadStructureStarts,
    GenerateStructureReferences,
    GenerateBiomes,
    BuildTerrain,
    GenerateFeatures,
    InitializeLight,
    Light,
    GenerateSpawn,
    Full,
}

/// Inputs used by generation tasks. The caller owns the world and generator.
pub struct WorldGenContext<L, G, S, I, M, U> {
    pub level: L,
    pub generator: G,
    pub structure_manager: S,
    pub light_engine: I,
    pub main_thread_executor: M,
    pub unsaved_listener: U,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChunkStep {
    pub target_status: ChunkStatus,
    pub direct_dependencies: ChunkDependencies,
    pub accumulated_dependencies: ChunkDependencies,
    pub block_state_write_radius: i32,
    pub task: ChunkStatusTask,
}

impl ChunkStep {
    pub fn accumulated_radius_of(&self, status: ChunkStatus) -> Option<usize> {
        if status == self.target_status {
            Some(0)
        } else {
            self.accumulated_dependencies.radius_of(status)
        }
    }

    pub fn apply<C, T, E>(
        &self,
        context: &C,
        chunk: T,
        work: impl FnOnce(&C, &Self, T) -> Result<T, E>,
        complete: impl FnOnce(&mut T, ChunkStatus),
    ) -> Result<T, E>
    where
        T: super::ChunkAccess,
    {
        let generating = chunk.persisted_status() < self.target_status;
        let mut chunk = work(context, self, chunk)?;
        if generating
            && chunk.persisted_status().chunk_type() == ChunkType::ProtoChunk
            && chunk.persisted_status() < self.target_status
        {
            complete(&mut chunk, self.target_status);
        }
        Ok(chunk)
    }
}

#[derive(Clone, Debug)]
pub struct ChunkPyramid([ChunkStep; 10]);

impl ChunkPyramid {
    pub fn step_to(&self, status: ChunkStatus) -> &ChunkStep {
        &self.0[status as usize]
    }

    fn build(generation: bool) -> Self {
        use ChunkStatus as S;
        use ChunkStatusTask as T;
        let mut steps: Vec<ChunkStep> = Vec::with_capacity(10);
        Self(std::array::from_fn(|index| {
            let status = S::ALL[index];
            let (requirements, write_radius, task): (&[(S, usize)], _, _) =
                match (generation, status) {
                    (true, S::StructureStarts) => (&[], -1, T::GenerateStructureStarts),
                    (false, S::StructureStarts) => (&[], -1, T::LoadStructureStarts),
                    (true, S::StructureReferences) => (
                        &[(S::StructureStarts, 8)],
                        -1,
                        T::GenerateStructureReferences,
                    ),
                    (true, S::Biomes) => (&[(S::StructureStarts, 8)], -1, T::GenerateBiomes),
                    (true, S::Terrain) => (
                        &[(S::StructureStarts, 8), (S::Biomes, 1)],
                        0,
                        T::BuildTerrain,
                    ),
                    (true, S::Features) => (
                        &[(S::StructureStarts, 8), (S::Terrain, 1)],
                        1,
                        T::GenerateFeatures,
                    ),
                    (_, S::InitializeLight) => (&[], -1, T::InitializeLight),
                    (true, S::Light) => (&[(S::InitializeLight, 1)], -1, T::Light),
                    (false, S::Light) => (&[], -1, T::Light),
                    (true, S::Spawn) => (&[(S::Biomes, 1)], -1, T::GenerateSpawn),
                    (_, S::Full) => (&[], -1, T::Full),
                    _ => (&[], -1, T::PassThrough),
                };
            let mut direct: Vec<S> = steps
                .last()
                .map(|parent| parent.target_status)
                .into_iter()
                .collect();
            for &(required, radius) in requirements {
                direct.resize(direct.len().max(radius + 1), required);
                for dependency in &mut direct[..=radius] {
                    *dependency = (*dependency).max(required);
                }
            }
            let mut accumulated = direct.clone();
            if let Some(parent) = steps.last() {
                let offset = direct
                    .iter()
                    .rposition(|&dep| dep >= parent.target_status)
                    .unwrap_or(0);
                for (distance, &required) in
                    parent.accumulated_dependencies.as_list().iter().enumerate()
                {
                    let radius = distance + offset;
                    if let Some(existing) = accumulated.get_mut(radius) {
                        *existing = (*existing).max(required);
                    } else {
                        accumulated.push(required);
                    }
                }
            }
            let step = ChunkStep {
                target_status: status,
                direct_dependencies: ChunkDependencies(direct),
                accumulated_dependencies: ChunkDependencies(accumulated),
                block_state_write_radius: write_radius,
                task,
            };
            steps.push(step.clone());
            step
        }))
    }
}

pub static GENERATION_PYRAMID: LazyLock<ChunkPyramid> = LazyLock::new(|| ChunkPyramid::build(true));
pub static LOADING_PYRAMID: LazyLock<ChunkPyramid> = LazyLock::new(|| ChunkPyramid::build(false));

pub fn max_chunk_coordinate_value() -> i32 {
    (33_554_431 >> 4)
        - (32
            + GENERATION_PYRAMID
                .step_to(ChunkStatus::Full)
                .accumulated_dependencies
                .len() as i32
            + 1)
            * 2
}
