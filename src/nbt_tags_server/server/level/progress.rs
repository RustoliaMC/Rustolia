//! World-load stages and progress reporting.

use super::super::super::resources::Identifier;
use super::ChunkPos;
use std::collections::HashMap;
use std::time::Instant;

pub trait ChunkLoadStatusView {
    type Status;
    fn move_to(&mut self, dimension: Identifier, center: ChunkPos);
    /// Reads a cell in the square grid, indexed from its northwestern corner.
    fn get(&self, x: i32, z: i32) -> Option<&Self::Status>;
    fn radius(&self) -> u32;
}

pub struct ChunkStatusGrid<T> {
    radius: u32,
    pub focus: Option<(Identifier, ChunkPos)>,
    cells: HashMap<(i32, i32), T>,
}

impl<T> ChunkStatusGrid<T> {
    pub fn new(radius: u32) -> Self {
        Self {
            radius,
            focus: None,
            cells: HashMap::new(),
        }
    }

    fn in_bounds(&self, x: i32, z: i32) -> bool {
        let side = u64::from(self.radius) * 2 + 1;
        x >= 0 && z >= 0 && (x as u64) < side && (z as u64) < side
    }

    pub fn chunk_at(&self, x: i32, z: i32) -> Option<(&Identifier, ChunkPos)> {
        if !self.in_bounds(x, z) {
            return None;
        }
        let (dimension, center) = self.focus.as_ref()?;
        let radius = i64::from(self.radius);
        let x = i32::try_from(i64::from(center.x) + i64::from(x) - radius).ok()?;
        let z = i32::try_from(i64::from(center.z) + i64::from(z) - radius).ok()?;
        Some((dimension, ChunkPos { x, z }))
    }

    pub fn set(&mut self, x: i32, z: i32, status: T) -> bool {
        if !self.in_bounds(x, z) {
            return false;
        }
        self.cells.insert((x, z), status);
        true
    }
}

impl<T> ChunkLoadStatusView for ChunkStatusGrid<T> {
    type Status = T;
    fn move_to(&mut self, dimension: Identifier, center: ChunkPos) {
        let focus = (dimension, center);
        if self.focus.as_ref() != Some(&focus) {
            self.focus = Some(focus);
            self.cells.clear();
        }
    }
    fn get(&self, x: i32, z: i32) -> Option<&T> {
        self.cells.get(&(x, z))
    }
    fn radius(&self) -> u32 {
        self.radius
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    StartServer,
    PrepareGlobalSpawn,
    LoadInitialChunks,
    LoadPlayerChunks,
}

pub trait LevelLoadListener {
    fn start(&mut self, _stage: Stage, _total: i32) {}
    fn update(&mut self, _stage: Stage, _current: i32, _total: i32) {}
    fn finish(&mut self, _stage: Stage) {}
    fn update_focus(&mut self, _dimension: &Identifier, _chunk: ChunkPos) {}
}

impl LevelLoadListener for () {}

pub fn compose<A: LevelLoadListener, B: LevelLoadListener>(
    first: A,
    second: B,
) -> impl LevelLoadListener {
    (first, second)
}

impl<A: LevelLoadListener, B: LevelLoadListener> LevelLoadListener for (A, B) {
    fn start(&mut self, stage: Stage, total: i32) {
        self.0.start(stage, total);
        self.1.start(stage, total);
    }
    fn update(&mut self, stage: Stage, current: i32, total: i32) {
        self.0.update(stage, current, total);
        self.1.update(stage, current, total);
    }
    fn finish(&mut self, stage: Stage) {
        self.0.finish(stage);
        self.1.finish(stage);
    }
    fn update_focus(&mut self, dimension: &Identifier, chunk: ChunkPos) {
        self.0.update_focus(dimension, chunk);
        self.1.update_focus(dimension, chunk);
    }
}

#[derive(Debug)]
pub struct LevelLoadProgressTracker {
    include_player_chunks: bool,
    total_weight: i32,
    finalized_weight: i32,
    segment_weight: i32,
    segment_fraction: f32,
}

impl LevelLoadProgressTracker {
    pub const SERVER_WEIGHT: i32 = 10;
    pub const PLAYER_CHUNKS_WEIGHT: i32 = 7 * 7;

    pub fn new(include_player_chunks: bool) -> Self {
        Self {
            include_player_chunks,
            total_weight: 0,
            finalized_weight: 0,
            segment_weight: 0,
            segment_fraction: 0.0,
        }
    }

    fn tracks(&self, stage: Stage) -> bool {
        stage == Stage::LoadInitialChunks
            || (self.include_player_chunks && stage == Stage::LoadPlayerChunks)
    }

    pub fn get(&self) -> f32 {
        if self.total_weight == 0 {
            return 0.0;
        }
        (self.finalized_weight as f32 + self.segment_fraction * self.segment_weight as f32)
            / self.total_weight as f32
    }
}

impl LevelLoadListener for LevelLoadProgressTracker {
    fn start(&mut self, stage: Stage, total: i32) {
        match stage {
            Stage::LoadInitialChunks => {
                let player = if self.include_player_chunks {
                    Self::PLAYER_CHUNKS_WEIGHT
                } else {
                    0
                };
                self.total_weight = total.wrapping_add(Self::SERVER_WEIGHT).wrapping_add(player);
                self.finalized_weight = self.finalized_weight.wrapping_add(Self::SERVER_WEIGHT);
                self.segment_weight = total;
                self.segment_fraction = 0.0;
            }
            Stage::LoadPlayerChunks if self.include_player_chunks => {
                self.segment_weight = Self::PLAYER_CHUNKS_WEIGHT;
                self.segment_fraction = 0.0;
            }
            _ => {}
        }
    }

    fn update(&mut self, stage: Stage, current: i32, total: i32) {
        if self.tracks(stage) {
            self.segment_fraction = if total == 0 {
                0.0
            } else {
                current as f32 / total as f32
            };
        }
    }

    fn finish(&mut self, stage: Stage) {
        if self.tracks(stage) {
            self.finalized_weight = self.finalized_weight.wrapping_add(self.segment_weight);
            self.segment_weight = 0;
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoadLog {
    SelectingSpawn(Option<Identifier>),
    PersistentChunks {
        total: i32,
        dimension: Option<Identifier>,
    },
    PlayerChunks(i32),
    PreparingSpawn(i32),
    Prepared(u64),
}

pub struct LoggingLevelLoadListener<C, L> {
    tracker: LevelLoadProgressTracker,
    dimension: Option<Identifier>,
    clock: C,
    log: L,
    start: Option<u64>,
    next_log: u64,
    closed: bool,
}

pub fn logging_listener(
    include_player_chunks: bool,
    dimension: Option<Identifier>,
    log: impl FnMut(LoadLog),
) -> impl LevelLoadListener {
    let start = Instant::now();
    LoggingLevelLoadListener::new(
        include_player_chunks,
        dimension,
        move || start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
        log,
    )
}

impl<C: FnMut() -> u64, L: FnMut(LoadLog)> LoggingLevelLoadListener<C, L> {
    pub fn new(
        include_player_chunks: bool,
        dimension: Option<Identifier>,
        clock: C,
        log: L,
    ) -> Self {
        Self {
            tracker: LevelLoadProgressTracker::new(include_player_chunks),
            dimension,
            clock,
            log,
            start: None,
            next_log: u64::MAX,
            closed: false,
        }
    }
}

impl<C: FnMut() -> u64, L: FnMut(LoadLog)> LevelLoadListener for LoggingLevelLoadListener<C, L> {
    fn start(&mut self, stage: Stage, total: i32) {
        if self.closed {
            return;
        }
        if self.start.is_none() {
            let now = (self.clock)();
            self.start = Some(now);
            self.next_log = now;
        }
        self.tracker.start(stage, total);
        let message = match stage {
            Stage::StartServer => return,
            Stage::PrepareGlobalSpawn => LoadLog::SelectingSpawn(self.dimension.clone()),
            Stage::LoadInitialChunks => LoadLog::PersistentChunks {
                total,
                dimension: self.dimension.clone(),
            },
            Stage::LoadPlayerChunks => LoadLog::PlayerChunks(total),
        };
        (self.log)(message);
    }

    fn update(&mut self, stage: Stage, current: i32, total: i32) {
        if self.closed {
            return;
        }
        self.tracker.update(stage, current, total);
        if (self.clock)() > self.next_log {
            self.next_log = self.next_log.saturating_add(500);
            (self.log)(LoadLog::PreparingSpawn(
                (self.tracker.get() * 100.0).floor() as i32,
            ));
        }
    }

    fn finish(&mut self, stage: Stage) {
        if self.closed {
            return;
        }
        self.tracker.finish(stage);
        let final_stage = if self.tracker.include_player_chunks {
            Stage::LoadPlayerChunks
        } else {
            Stage::LoadInitialChunks
        };
        if stage == final_stage {
            let now = (self.clock)();
            (self.log)(LoadLog::Prepared(
                now.saturating_sub(self.start.unwrap_or(now)),
            ));
            self.closed = true;
        }
    }
}
