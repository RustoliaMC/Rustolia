//! EnderDragon.findClosestNode and findPath. Sample heights once per dragon
//! from the destination owner's acquired columns, including its ten spikes.
use super::*;
use crate::terrain::{
    SPIKE_CENTERS,
    trig::{cos, sin},
};
use crate::ticket::FULL_CHUNK_LEVEL;

const LINKS: [u32; 24] = [
    6146, 8197, 8202, 16404, 32808, 32848, 65696, 131392, 131712, 263424, 526848, 525313, 1581057,
    3166214, 2138120, 6373424, 4358208, 12910976, 9044480, 9706496, 15216640, 13688832, 11763712,
    8257536,
];

#[derive(Clone)]
pub(super) struct Route {
    nodes: [Point; 24],
    pub podium: Point,
    pub arena: bool,
    sampled: bool,
}

fn node(i: usize) -> (i32, i32, i32) {
    let (radius, n, count, elevation) = match i {
        0..12 => (60., i, 12., 5),
        12..20 => (40., i - 12, 8., 15),
        _ => (20., i - 20, 4., 5),
    };
    let angle = 2. * (-std::f32::consts::PI + (std::f64::consts::PI / count) as f32 * n as f32);
    (
        (radius * cos(angle)).floor() as i32,
        (radius * sin(angle)).floor() as i32,
        elevation,
    )
}

impl Route {
    // Independent dragons have no arena ticket. Use the vanilla origin and
    // minimum flight altitude without acquiring distant chunks on a worker.
    pub fn independent() -> Self {
        Self {
            nodes: std::array::from_fn(|i| {
                let (x, z, _) = node(i);
                [x, 73, z].map(f64::from)
            }),
            podium: [0.5, 64., 0.5],
            arena: false,
            sampled: false,
        }
    }

    pub fn sample_local(&mut self, chunks: &Chunks, live: &TickWorld, dimension: BuiltinDimension) {
        if self.sampled {
            return;
        }
        self.sampled = true;
        let height = |x, z| {
            let key = ChunkPos::new(x >> 4, z >> 4);
            if !live.owns(key) {
                return None;
            }
            chunks
                .get(&key)?
                .chunk
                .read()
                .unwrap()
                .heightmap(
                    "MOTION_BLOCKING_NO_LEAVES",
                    x,
                    z,
                    dimension.build_range().len() as u32,
                )
                .ok()
                .flatten()
        };
        for (i, point) in self.nodes.iter_mut().enumerate() {
            let (x, z, offset) = node(i);
            if let Some(top) = height(x, z) {
                point[1] = f64::from(73.max(top + offset));
            }
        }
        if let Some(top) = height(0, 0) {
            self.podium[1] = f64::from(top);
        }
    }

    pub fn load(world: &World) -> io::Result<Self> {
        let mut columns = Vec::new();
        let mut include = |x: i32, z: i32| {
            let column = (ChunkPos::new(x >> 4, z >> 4), FULL_CHUNK_LEVEL);
            if !columns.contains(&column) {
                columns.push(column);
            }
        };
        include(0, 0);
        for [x, z] in SPIKE_CENTERS {
            include(x, z);
        }
        for i in 0..24 {
            let (x, z, _) = node(i);
            include(x, z);
        }
        let arena = world.portal_columns(CENTER, columns)?;
        let registry = world
            .registry
            .as_deref()
            .ok_or_else(|| invalid("missing End registry"))?;
        let height = |x: i32, z: i32| -> io::Result<i32> {
            let chunk = arena
                .chunk(ChunkPos::new(x >> 4, z >> 4))
                .ok_or_else(|| invalid("missing dragon column"))?;
            for y in BuiltinDimension::End.build_range().rev() {
                let meta = chunk
                    .block(x, y, z)
                    .and_then(|b| registry.chunk_metadata(b))
                    .ok_or_else(|| invalid("missing dragon height metadata"))?;
                if meta.motion_blocking_no_leaves {
                    return Ok(y + 1);
                }
            }
            Ok(0)
        };
        let mut nodes = [[0.; 3]; 24];
        for (i, point) in nodes.iter_mut().enumerate() {
            let (x, z, delta) = node(i);
            *point = [x, (height(x, z)? + delta).max(73), z].map(f64::from);
        }
        let podium = [0.5, f64::from(height(0, 0)?), 0.5];
        world.activate_crystals(&arena)?;
        Ok(Self {
            nodes,
            podium,
            arena: true,
            sampled: true,
        })
    }

    pub fn closest(&self, pos: Point, crystals: usize) -> usize {
        let mut best = (0, 10000.);
        let first = if crystals == 0 { 12 } else { 0 };
        for (i, &node) in self.nodes.iter().enumerate().skip(first) {
            let distance = distance(node, pos.map(f64::floor)) as f32;
            if distance < best.1 {
                best = (i, distance);
            }
        }
        best.0
    }

    /// Reconstruct in reverse so advancing past the starting node and
    /// popping subsequent waypoints does not shift a vector every tick.
    pub fn path(&self, from: usize, to: usize, crystals: usize) -> Vec<Point> {
        let edge = |a: usize, b: usize| (distance(self.nodes[a], self.nodes[b]) as f32).sqrt();
        let mut costs = [f32::INFINITY; 24];
        let mut prev = [None; 24];
        let mut open = vec![from];
        let mut closed = [false; 24];
        let mut closest = from;
        costs[from] = 0.;
        while !open.is_empty() {
            let score = |i: usize| costs[i] + edge(i, to);
            let mut first = 0;
            for k in 1..open.len() {
                if score(open[k]) < score(open[first]) {
                    first = k;
                }
            }
            let here = open.swap_remove(first);
            if edge(here, to) < edge(closest, to) {
                closest = here;
            }
            if here == to {
                break;
            }
            closed[here] = true;
            let min = if crystals == 0 { 12 } else { 0 };
            for i in min..24 {
                if LINKS[here] & (1 << i) == 0 || closed[i] {
                    continue;
                }
                let cost = costs[here] + edge(here, i);
                if cost < costs[i] {
                    if costs[i].is_infinite() {
                        open.push(i);
                    }
                    prev[i] = Some(here);
                    costs[i] = cost;
                }
            }
        }
        let mut path = Vec::new();
        while let Some(next) = prev[closest] {
            path.push(self.nodes[closest]);
            closest = next;
        }
        path
    }
}
