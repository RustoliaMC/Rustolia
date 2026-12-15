//! Level coordinates, demo restrictions, entity queries, and load progress.
pub mod progress;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ColumnPos {
    pub x: i32,
    pub z: i32,
}

impl ColumnPos {
    pub const fn as_long(x: i32, z: i32) -> i64 {
        (x as u32 as i64) | ((z as i64) << 32)
    }

    pub const fn to_long(self) -> i64 {
        Self::as_long(self.x, self.z)
    }
    pub const fn get_x(packed: i64) -> i32 {
        packed as i32
    }
    pub const fn get_z(packed: i64) -> i32 {
        (packed >> 32) as i32
    }
    pub fn java_hash_code(self) -> i32 {
        let transform = |v: i32| v.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        transform(self.x) ^ transform(self.z ^ -559_038_737)
    }

    pub const fn to_chunk_pos(self) -> ChunkPos {
        ChunkPos {
            x: self.x >> 4,
            z: self.z >> 4,
        }
    }
}

impl std::fmt::Display for ColumnPos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}, {}]", self.x, self.z)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ParticleStatus {
    All,
    Decreased,
    Minimal,
}

impl ParticleStatus {
    pub const fn from_id(id: i32) -> Self {
        match id.rem_euclid(3) {
            0 => Self::All,
            1 => Self::Decreased,
            _ => Self::Minimal,
        }
    }

    pub const fn id(self) -> u8 {
        self as u8
    }

    pub const fn caption(self) -> &'static str {
        match self {
            Self::All => "options.particles.all",
            Self::Decreased => "options.particles.decreased",
            Self::Minimal => "options.particles.minimal",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DemoMessage {
    Intro,
    Hint(u8),
    Day(i64),
    Warning,
    Reminder,
}

#[derive(Default, Debug)]
pub struct DemoMode {
    displayed_intro: bool,
    ended: bool,
    reminder_ticks: u32,
    ticks: u32,
}

impl DemoMode {
    pub const DEMO_DAYS: u8 = 5;
    pub const TOTAL_PLAY_TICKS: i64 = 120_500;

    pub fn tick(&mut self, time: i64, mut send: impl FnMut(DemoMessage)) {
        self.ticks = self.ticks.saturating_add(1);
        if !self.displayed_intro && self.ticks > 20 {
            self.displayed_intro = true;
            send(DemoMessage::Intro);
        }
        self.ended = time > Self::TOTAL_PLAY_TICKS;
        if self.ended {
            self.reminder_ticks = self.reminder_ticks.saturating_add(1);
        }
        let day = time / 24_000 + 1;
        let tick = time % 24_000;
        match (day, tick) {
            (6, 500) => send(DemoMessage::Hint(4)),
            (day, 500) if day <= 5 => send(DemoMessage::Day(day)),
            (1, 100) => send(DemoMessage::Hint(1)),
            (1, 175) => send(DemoMessage::Hint(2)),
            (1, 250) => send(DemoMessage::Hint(3)),
            (5, 22_000) => send(DemoMessage::Warning),
            _ => {}
        }
    }

    /// Controls block breaking and item interactions. A blocked item interaction returns PASS.
    pub fn allow_interaction(&mut self, send: impl FnOnce(DemoMessage)) -> bool {
        if self.ended && self.reminder_ticks > 100 {
            self.reminder_ticks = 0;
            send(DemoMessage::Reminder);
        }
        !self.ended
    }
}

pub type Vec3 = [f64; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub fn contains(self, position: Vec3) -> bool {
        (0..3).all(|axis| self.min[axis] <= position[axis] && position[axis] < self.max[axis])
    }
}

pub trait ServerEntityGetter {
    type Entity;
    type Level;

    fn level(&self) -> &Self::Level;
    fn local_players(&self) -> impl IntoIterator<Item = &Self::Entity>;
    fn entities_in(&self, bounds: Bounds) -> impl IntoIterator<Item = &Self::Entity>;
    fn position(&self, entity: &Self::Entity) -> Vec3;

    fn nearest<'a>(
        &'a self,
        entities: impl IntoIterator<Item = &'a Self::Entity>,
        position: Vec3,
        mut accepts: impl FnMut(&Self::Entity) -> bool,
    ) -> Option<&'a Self::Entity> {
        self.nearest_with_limit(entities, position, -1.0, &mut accepts)
    }

    fn nearest_with_limit<'a>(
        &'a self,
        entities: impl IntoIterator<Item = &'a Self::Entity>,
        position: Vec3,
        mut best: f64,
        mut accepts: impl FnMut(&Self::Entity) -> bool,
    ) -> Option<&'a Self::Entity> {
        let mut result = None;
        for entity in entities {
            if accepts(entity) {
                let distance = self
                    .position(entity)
                    .into_iter()
                    .zip(position)
                    .map(|(a, b)| (a - b) * (a - b))
                    .sum::<f64>();
                if best == -1.0 || distance < best {
                    best = distance;
                    result = Some(entity);
                }
            }
        }
        result
    }

    fn nearest_player(
        &self,
        source: Option<&Self::Entity>,
        position: Vec3,
        mut conditions: impl FnMut(&Self::Level, Option<&Self::Entity>, &Self::Entity) -> bool,
    ) -> Option<&Self::Entity> {
        self.nearest(self.local_players(), position, |entity| {
            conditions(self.level(), source, entity)
        })
    }

    fn nearest_entity(
        &self,
        bounds: Bounds,
        source: Option<&Self::Entity>,
        position: Vec3,
        mut conditions: impl FnMut(&Self::Level, Option<&Self::Entity>, &Self::Entity) -> bool,
    ) -> Option<&Self::Entity> {
        self.nearest(self.entities_in(bounds), position, |entity| {
            conditions(self.level(), source, entity)
        })
    }

    fn nearest_tagged_entity(
        &self,
        bounds: Bounds,
        source: Option<&Self::Entity>,
        position: Vec3,
        mut tagged: impl FnMut(&Self::Entity) -> bool,
        mut conditions: impl FnMut(&Self::Level, Option<&Self::Entity>, &Self::Entity) -> bool,
    ) -> Option<&Self::Entity> {
        self.nearest_with_limit(self.entities_in(bounds), position, f64::MAX, |entity| {
            tagged(entity) && conditions(self.level(), source, entity)
        })
    }

    fn nearby_players(
        &self,
        bounds: Bounds,
        source: &Self::Entity,
        mut conditions: impl FnMut(&Self::Level, &Self::Entity, &Self::Entity) -> bool,
    ) -> Vec<&Self::Entity> {
        self.local_players()
            .into_iter()
            .filter(|player| {
                bounds.contains(self.position(player)) && conditions(self.level(), source, player)
            })
            .collect()
    }

    fn nearby_entities(
        &self,
        bounds: Bounds,
        source: &Self::Entity,
        mut conditions: impl FnMut(&Self::Level, &Self::Entity, &Self::Entity) -> bool,
    ) -> Vec<&Self::Entity> {
        self.entities_in(bounds)
            .into_iter()
            .filter(|entity| conditions(self.level(), source, entity))
            .collect()
    }
}
