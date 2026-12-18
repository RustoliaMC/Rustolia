use super::*;
use std::f64::consts::{PI, TAU};

/// Two passes, each centered on the best point from the previous pass.
/// Java stores angle and radius as floats but evaluates trig as doubles.
pub(super) fn spawn(sampler: &ClimateSampler<'_>, targets: &[Vec<(usize, Parameter)>]) -> [i32; 3] {
    if targets.is_empty() {
        return [0; 3];
    }
    let fitness = |x: i32, z: i32| {
        let coordinates = sampler.sample_quart([x >> 2, 0, z >> 2]).0;
        let min = targets
            .iter()
            .map(|point| {
                point
                    .iter()
                    .map(|(axis, range)| range.distance(coordinates[*axis]).pow(2))
                    .sum::<i64>()
            })
            .min()
            .unwrap();
        min * 2048i64.pow(2) + i64::from(x).pow(2) + i64::from(z).pow(2)
    };
    let mut best = [0; 3];
    let mut score = fitness(0, 0);
    if score == 0 {
        return best;
    }
    for (max, step) in [(2048., 512f32), (512., 32.)] {
        let [ox, _, oz] = best;
        let mut angle = 0f32;
        let mut radius = step;
        while radius <= max {
            let x = ox + (f64::from(angle).sin() * f64::from(radius)) as i32;
            let z = oz + (f64::from(angle).cos() * f64::from(radius)) as i32;
            let candidate = fitness(x, z);
            if candidate < score {
                best = [x, 0, z];
                score = candidate;
            }
            angle += step / radius;
            if f64::from(angle) > TAU {
                angle = 0.;
                radius += step;
            }
        }
    }
    best
}

#[derive(Debug)]
pub(super) struct Rings {
    pub distance: i32,
    pub spread: i32,
    pub count: i32,
    pub preferred: Vec<u32>,
}

pub(crate) struct RingSearch {
    origin: ChunkPos,
    random: LegacyRandomSource,
    relocated: OnceLock<ChunkPos>,
}

impl RingSearch {
    pub(super) fn near(&self, chunk: ChunkPos, radius: u32) -> bool {
        // Relocation samples up to 112 blocks from the chunk center.
        self.origin.x.abs_diff(chunk.x) <= radius + 7
            && self.origin.z.abs_diff(chunk.z) <= radius + 7
    }
}

impl Rings {
    pub(super) fn searches(&self, seed: i64) -> Vec<RingSearch> {
        let mut rng = LegacyRandomSource::new(seed);
        let mut angle = rng.next_double() * PI * 2.;
        let (mut circle, mut pos, mut spread) = (0, 0, self.spread);
        let mut searches = Vec::with_capacity(self.count as usize);
        for i in 0..self.count {
            let distance = f64::from(4 * self.distance + self.distance * circle * 6)
                + (rng.next_double() - 0.5) * (f64::from(self.distance) * 2.5);
            let chunk = ChunkPos::new(
                (angle.cos() * distance + 0.5).floor() as i32,
                (angle.sin() * distance + 0.5).floor() as i32,
            );
            searches.push(RingSearch {
                origin: chunk,
                random: rng.fork(),
                relocated: OnceLock::new(),
            });
            angle += TAU / f64::from(spread);
            pos += 1;
            if pos == spread {
                circle += 1;
                pos = 0;
                spread += 2 * spread / (circle + 1);
                spread = spread.min(self.count - i);
                angle += rng.next_double() * PI * 2.;
            }
        }
        searches
    }

    pub(super) fn resolve(&self, sampler: &ClimateSampler<'_>, search: &RingSearch) -> ChunkPos {
        *search
            .relocated
            .get_or_init(|| self.relocate(sampler, search.origin, search.random.clone()))
    }

    pub fn generate(&self, sampler: &ClimateSampler<'_>, seed: i64) -> Vec<ChunkPos> {
        self.resolve_all(sampler, &self.searches(seed))
    }

    pub(super) fn resolve_all(
        &self,
        sampler: &ClimateSampler<'_>,
        searches: &[RingSearch],
    ) -> Vec<ChunkPos> {
        if searches.is_empty() {
            return Vec::new();
        }
        // Keep every fork in ring order. The independent biome scans are
        // CPU-heavy and can run concurrently, as in Java's background pool.
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        let mut positions = vec![ChunkPos::new(0, 0); searches.len()];
        let width = searches.len().div_ceil(workers);
        std::thread::scope(|scope| {
            for (jobs, output) in searches.chunks(width).zip(positions.chunks_mut(width)) {
                let relocate = move || {
                    for (search, out) in jobs.iter().zip(output) {
                        *out = self.resolve(sampler, search);
                    }
                };
                if workers == 1 {
                    relocate();
                } else {
                    scope.spawn(relocate);
                }
            }
        });
        positions
    }

    /// BiomeSource.findBiomeHorizontal scans the full 112 block square
    /// at quart resolution and uses reservoir sampling over allowed cells.
    fn relocate(
        &self,
        sampler: &ClimateSampler<'_>,
        chunk: ChunkPos,
        mut rng: LegacyRandomSource,
    ) -> ChunkPos {
        if let Some(biome) = sampler.fixed {
            // FixedBiomeSource.findBiomeHorizontal samples blocks directly.
            if self.preferred.binary_search(&biome).is_err() {
                return chunk;
            }
            return ChunkPos::new(
                ((chunk.x << 4) + 8 - 112 + rng.next_bounded(225)) >> 4,
                ((chunk.z << 4) + 8 - 112 + rng.next_bounded(225)) >> 4,
            );
        }
        let mut resolver = sampler.resolver();
        let cx = (chunk.x << 2) + 2;
        let cz = (chunk.z << 2) + 2;
        let mut best = chunk;
        let mut found = 0;
        for z in cz - 28..=cz + 28 {
            for x in cx - 28..=cx + 28 {
                let biome = resolver.biome_quart([x, 0, z]);
                if self.preferred.binary_search(&biome).is_ok() {
                    if found == 0 || rng.next_bounded(found + 1) == 0 {
                        best = ChunkPos::new(x >> 2, z >> 2);
                    }
                    found += 1;
                }
            }
        }
        best
    }
}
