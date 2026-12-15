use super::ChunkPos;
use std::collections::{BinaryHeap, HashMap};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_VIEW_DISTANCE: i32 = 32;
pub const GENERAL_AREA_VIEW_DISTANCE_BLOCKS: i32 = (MAX_VIEW_DISTANCE + 1) * 16;
pub const GENERAL_SMALL_AREA_VIEW_DISTANCE_BLOCKS: i32 = 160;
pub const GENERAL_REALLY_SMALL_AREA_VIEW_DISTANCE_BLOCKS: i32 = 48;

pub struct ChunkTickConstants;
impl ChunkTickConstants {
    pub const PLAYER_SPAWN_TRACK_RANGE: i32 = 8;
    pub const NARROW_SPAWN_TRACK_RANGE: i32 = 5;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NearbyMapType {
    General,
    GeneralSmall,
    GeneralReallySmall,
    GeneralReallyReallySmall,
    TickViewDistance,
    ViewDistance,
    SpawnRange,
}
impl NearbyMapType {
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::GeneralSmall,
        Self::GeneralReallySmall,
        Self::GeneralReallyReallySmall,
        Self::TickViewDistance,
        Self::ViewDistance,
        Self::SpawnRange,
    ];
    pub const SPAWN_CHUNK_DISTANCE: Self = Self::SpawnRange;
}

#[derive(Debug, Clone, Copy)]
pub struct PlayerArea {
    pub center: ChunkPos,
    pub tick_view_distance: i32,
    pub view_distance: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NearbyError {
    AlreadyTracked,
    NotTracked,
    InvalidDistance,
}

#[derive(Debug)]
pub struct TrackedChunk {
    identity: u64,
    players: [Vec<u64>; 7],
    pub update_count: u64,
}
impl Default for TrackedChunk {
    fn default() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        Self {
            identity: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            players: Default::default(),
            update_count: 0,
        }
    }
}
impl TrackedChunk {
    pub fn identity(&self) -> u64 {
        self.identity
    }

    pub fn players(&self, map: NearbyMapType) -> Option<&[u64]> {
        let players = &self.players[map as usize];
        (!players.is_empty()).then_some(players)
    }
    pub fn spawn_requests(&self) -> usize {
        self.players[NearbyMapType::SpawnRange as usize].len()
    }
}

pub struct NearbyPlayers {
    general_radius: i32,
    players: HashMap<u64, PlayerArea>,
    chunks: HashMap<u64, TrackedChunk>,
    spawn_request: Option<Box<dyn FnMut(ChunkPos, bool) + Send>>,
}
impl Default for NearbyPlayers {
    fn default() -> Self {
        Self::new(MAX_VIEW_DISTANCE).expect("default view distance is supported")
    }
}
impl NearbyPlayers {
    pub fn new(max_view_distance: i32) -> Option<Self> {
        let general_radius = max_view_distance.max(MAX_VIEW_DISTANCE).checked_add(1)?;
        (general_radius <= 1024).then(|| Self {
            general_radius,
            players: HashMap::new(),
            chunks: HashMap::new(),
            spawn_request: None,
        })
    }
    /// Installs the spawn ticking hook and replays existing requests.
    pub fn with_spawn_requests(
        mut self,
        mut listener: impl FnMut(ChunkPos, bool) + Send + 'static,
    ) -> Self {
        for (&key, chunk) in &self.chunks {
            for _ in 0..chunk.spawn_requests() {
                listener(ChunkPos::from_key(key), true);
            }
        }
        self.spawn_request = Some(Box::new(listener));
        self
    }
    pub fn get_chunk(&self, pos: ChunkPos) -> Option<&TrackedChunk> {
        self.chunks.get(&pos.key())
    }
    pub fn players(&self, pos: ChunkPos, map: NearbyMapType) -> Option<&[u64]> {
        self.get_chunk(pos)?.players(map)
    }
    pub fn players_by_block(&self, x: i32, z: i32, map: NearbyMapType) -> Option<&[u64]> {
        self.players(ChunkPos::from_block(x, z), map)
    }
    fn radii(&self, area: PlayerArea) -> [i32; 7] {
        [
            self.general_radius,
            10,
            3,
            2,
            area.tick_view_distance,
            area.view_distance,
            ChunkTickConstants::PLAYER_SPAWN_TRACK_RANGE,
        ]
    }
    fn validate(&self, area: PlayerArea) -> Result<(), NearbyError> {
        if [area.tick_view_distance, area.view_distance]
            .iter()
            .all(|r| (0..=self.general_radius + 1).contains(r))
        {
            Ok(())
        } else {
            Err(NearbyError::InvalidDistance)
        }
    }
    pub fn add_player(&mut self, id: u64, area: PlayerArea) -> Result<(), NearbyError> {
        if self.players.contains_key(&id) {
            return Err(NearbyError::AlreadyTracked);
        }
        self.validate(area)?;
        for map in NearbyMapType::ALL {
            self.add(id, map, area.center);
        }
        for (map, radius) in NearbyMapType::ALL.into_iter().zip(self.radii(area)) {
            for pos in square(area.center, radius).filter(|p| *p != area.center) {
                self.add(id, map, pos);
            }
        }
        self.players.insert(id, area);
        Ok(())
    }
    pub fn tick_player(&mut self, id: u64, area: PlayerArea) -> Result<(), NearbyError> {
        let old = *self.players.get(&id).ok_or(NearbyError::NotTracked)?;
        self.validate(area)?;
        for ((map, old_radius), new_radius) in NearbyMapType::ALL
            .into_iter()
            .zip(self.radii(old))
            .zip(self.radii(area))
        {
            let dx = area.center.x.wrapping_sub(old.center.x);
            let dz = area.center.z.wrapping_sub(old.center.z);
            let distance = dx.unsigned_abs().max(dz.unsigned_abs());
            if old_radius == new_radius && distance <= (2 * old_radius) as u32 {
                // Preserve Canvas's four directed strips on ordinary movement.
                let right = if dx < 0 { -1 } else { 1 };
                let up = if dz < 0 { -1 } else { 1 };
                let x = old_radius * right;
                let z = old_radius * up;
                let strips = [
                    (true, x + right, dx + x + right, dz - z, z + up),
                    (true, dx - x, dx + x + right, z + up, dz + z + up),
                    (false, -x, dx - x, dz - z, z + up),
                    (false, -x, x + right, -z, dz - z),
                ];
                for (add, x0, x1, z0, z1) in strips {
                    let width = (x1 - x0).unsigned_abs() as i32;
                    let height = (z1 - z0).unsigned_abs() as i32;
                    for i in 0..width {
                        for j in 0..height {
                            let pos = ChunkPos::new(
                                old.center.x.wrapping_add(x0 + i * right),
                                old.center.z.wrapping_add(z0 + j * up),
                            );
                            if add {
                                self.add(id, map, pos);
                            } else {
                                self.remove(id, map, pos);
                            }
                        }
                    }
                }
            } else {
                for pos in square(old.center, old_radius)
                    .filter(|p| !contains(area.center, new_radius, *p))
                {
                    self.remove(id, map, pos);
                }
                for pos in square(area.center, new_radius)
                    .filter(|p| !contains(old.center, old_radius, *p))
                {
                    self.add(id, map, pos);
                }
            }
        }
        self.players.insert(id, area);
        Ok(())
    }
    pub fn remove_player(&mut self, id: u64) -> bool {
        let Some(area) = self.players.remove(&id) else {
            return false;
        };
        for (map, radius) in NearbyMapType::ALL.into_iter().zip(self.radii(area)) {
            for pos in square(area.center, radius) {
                self.remove(id, map, pos);
            }
        }
        true
    }
    pub fn clear(&mut self) {
        let players: Vec<_> = self.players.keys().copied().collect();
        for player in players {
            self.remove_player(player);
        }
    }
    fn add(&mut self, id: u64, map: NearbyMapType, pos: ChunkPos) {
        let chunk = self.chunks.entry(pos.key()).or_default();
        chunk.update_count = chunk.update_count.wrapping_add(1);
        chunk.players[map as usize].push(id);
        if map == NearbyMapType::SpawnRange {
            if let Some(listener) = &mut self.spawn_request {
                listener(pos, true);
            }
        }
    }
    fn remove(&mut self, id: u64, map: NearbyMapType, pos: ChunkPos) {
        if let std::collections::hash_map::Entry::Occupied(mut entry) = self.chunks.entry(pos.key())
        {
            let chunk = entry.get_mut();
            let list = &mut chunk.players[map as usize];
            if let Some(index) = list.iter().position(|p| *p == id) {
                list.swap_remove(index);
                if map == NearbyMapType::SpawnRange {
                    if let Some(listener) = &mut self.spawn_request {
                        listener(pos, false);
                    }
                }
                chunk.update_count = chunk.update_count.wrapping_add(1);
            }
            if chunk.players.iter().all(Vec::is_empty) {
                entry.remove();
            }
        }
    }
}

fn square(center: ChunkPos, radius: i32) -> impl Iterator<Item = ChunkPos> {
    (-radius..=radius).flat_map(move |x| {
        (-radius..=radius)
            .map(move |z| ChunkPos::new(center.x.wrapping_add(x), center.z.wrapping_add(z)))
    })
}
fn contains(center: ChunkPos, radius: i32, point: ChunkPos) -> bool {
    point.x.wrapping_sub(center.x).unsigned_abs() <= radius as u32
        && point.z.wrapping_sub(center.z).unsigned_abs() <= radius as u32
}

pub struct ParallelSearchRadiusIteration;

struct RadiusOrder {
    search: OnceLock<Vec<ChunkPos>>,
    euclidean: OnceLock<Vec<ChunkPos>>,
}
impl RadiusOrder {
    const fn new() -> Self {
        Self {
            search: OnceLock::new(),
            euclidean: OnceLock::new(),
        }
    }
    fn search(&self, radius: i32) -> &[ChunkPos] {
        self.search.get_or_init(|| generate(radius))
    }
    fn euclidean(&self, radius: i32) -> &[ChunkPos] {
        self.euclidean.get_or_init(|| {
            let mut order = self.search(radius).to_vec();
            order.sort_by_key(|p| p.x * p.x + p.z * p.z);
            order
        })
    }
}

pub struct ConfiguredRadiusIterations {
    max_radius: i32,
    table: Box<[RadiusOrder]>,
}
impl ConfiguredRadiusIterations {
    pub fn new(max_view_distance: i32) -> Option<Self> {
        let max_radius = max_view_distance.max(MAX_VIEW_DISTANCE).checked_add(2)?;
        if max_radius > 1025 {
            return None;
        }
        let table = (0..=max_radius).map(|_| RadiusOrder::new()).collect();
        Some(Self { max_radius, table })
    }
    pub fn search(&self, radius: i32) -> Option<&[ChunkPos]> {
        let radius = radius.min(self.max_radius);
        Some(
            self.table
                .get(usize::try_from(radius).ok()?)?
                .search(radius),
        )
    }
    pub fn euclidean(&self, radius: i32) -> Option<&[ChunkPos]> {
        Some(
            self.table
                .get(usize::try_from(radius).ok()?)?
                .euclidean(radius),
        )
    }
}

impl ParallelSearchRadiusIteration {
    pub const MAX_RADIUS: i32 = MAX_VIEW_DISTANCE + 2;
    const TABLE_LEN: usize = Self::MAX_RADIUS as usize + 1;
    fn table() -> &'static [RadiusOrder; Self::TABLE_LEN] {
        static TABLE: [RadiusOrder; ParallelSearchRadiusIteration::TABLE_LEN] =
            [const { RadiusOrder::new() }; ParallelSearchRadiusIteration::TABLE_LEN];
        &TABLE
    }
    pub fn search(radius: i32) -> Option<&'static [ChunkPos]> {
        let radius = radius.min(Self::MAX_RADIUS);
        Some(
            Self::table()
                .get(usize::try_from(radius).ok()?)?
                .search(radius),
        )
    }
    pub fn euclidean(radius: i32) -> Option<&'static [ChunkPos]> {
        Some(
            Self::table()
                .get(usize::try_from(radius).ok()?)?
                .euclidean(radius),
        )
    }
}

fn append_quadrants(result: &mut Vec<ChunkPos>, x: i32, z: i32) {
    result.push(ChunkPos::new(x, z));
    if x != 0 {
        result.push(ChunkPos::new(-x, z));
    }
    if x != 0 && z != 0 {
        result.push(ChunkPos::new(-x, -z));
    }
    if z != 0 {
        result.push(ChunkPos::new(x, -z));
    }
}

fn generate(radius: i32) -> Vec<ChunkPos> {
    let width = (2 * radius + 1) as usize;
    let mut result = Vec::with_capacity(width * width);
    for distance in 0..=2 * radius {
        // Canvas's first-quadrant BFS supplies larger X first. Spreading starts
        // with the last candidate, then chooses the farthest, breaking ties by X.
        let min = (distance - radius).max(0);
        let max = distance.min(radius);
        append_quadrants(&mut result, min, distance - min);
        if min == max {
            continue;
        }
        append_quadrants(&mut result, max, distance - max);
        // Within a distance band the Chebyshev separation is the X separation.
        // The point farthest from adjacent selected points is their midpoint.
        let mut gaps = BinaryHeap::new();
        let push = |gaps: &mut BinaryHeap<_>, low: i32, high: i32| {
            if high - low > 1 {
                let x = (low + high + 1) / 2;
                gaps.push((high - x, x, low, high));
            }
        };
        push(&mut gaps, min, max);
        while let Some((_, x, low, high)) = gaps.pop() {
            append_quadrants(&mut result, x, distance - x);
            push(&mut gaps, low, x);
            push(&mut gaps, x, high);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_map_radii_and_overlap() {
        let mut players = NearbyPlayers::default();
        let mut area = PlayerArea {
            center: ChunkPos::new(-1, 0),
            tick_view_distance: 5,
            view_distance: 12,
        };
        players.add_player(1, area).unwrap();
        for (map, radius) in NearbyMapType::ALL.into_iter().zip([33, 10, 3, 2, 5, 12, 8]) {
            assert_eq!(
                players.players(ChunkPos::new(radius - 1, radius), map),
                Some(&[1][..])
            );
            assert_eq!(players.players(ChunkPos::new(radius, radius), map), None);
        }
        let chunk = area.center;
        assert_eq!(players.get_chunk(chunk).unwrap().update_count, 7);
        area.center.x += 1;
        players.tick_player(1, area).unwrap();
        assert_eq!(players.get_chunk(chunk).unwrap().update_count, 7);
        assert!(players.remove_player(1));
        assert!(players.get_chunk(chunk).is_none());
    }

    #[test]
    fn canvas_distance_bands_spread_and_expand() {
        let expected = [
            (0, 0),
            (0, 1),
            (0, -1),
            (1, 0),
            (-1, 0),
            (0, 2),
            (0, -2),
            (2, 0),
            (-2, 0),
            (1, 1),
            (-1, 1),
            (-1, -1),
            (1, -1),
        ];
        let result = ParallelSearchRadiusIteration::search(2).unwrap();
        assert_eq!(
            &result[..expected.len()],
            &expected.map(|(x, z)| ChunkPos::new(x, z))
        );
        assert_eq!(result.len(), 25);
        assert_eq!(
            ParallelSearchRadiusIteration::search(400).unwrap().len(),
            69 * 69
        );
        assert!(ParallelSearchRadiusIteration::euclidean(35).is_none());
        assert!(ParallelSearchRadiusIteration::search(-1).is_none());
        assert_eq!(
            ParallelSearchRadiusIteration::euclidean(2).unwrap()[5],
            ChunkPos::new(1, 1)
        );
    }
}
