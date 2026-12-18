use std::collections::HashSet;
use std::hash::Hash;

use super::keys;

use super::super::{BlockPos, LevelHeightAccessor, Vec3};

pub trait BiomeResolver {
    type Biome;
    fn noise_biome(&mut self, quart: BlockPos) -> Self::Biome;

    fn biomes_within(&mut self, center: BlockPos, radius: i32) -> HashSet<Self::Biome>
    where
        Self::Biome: Eq + Hash,
    {
        let min = center.map(|n| n.wrapping_sub(radius) >> 2);
        let max = center.map(|n| n.wrapping_add(radius) >> 2);
        let mut biomes = HashSet::new();
        for z in min[2]..=max[2] {
            for x in min[0]..=max[0] {
                for y in min[1]..=max[1] {
                    biomes.insert(self.noise_biome([x, y, z]));
                }
            }
        }
        biomes
    }
}

impl<F, B> BiomeResolver for F
where
    F: FnMut(BlockPos) -> B,
{
    type Biome = B;
    fn noise_biome(&mut self, quart: BlockPos) -> B {
        self(quart)
    }
}

#[derive(Clone, Debug)]
pub struct BiomeManager<R> {
    resolver: R,
    zoom_seed: i64,
}

impl<R> BiomeManager<R> {
    pub const CHUNK_CENTER_QUART: i32 = 2;

    pub const fn new(resolver: R, zoom_seed: i64) -> Self {
        Self {
            resolver,
            zoom_seed,
        }
    }

    pub fn from_world_seed(resolver: R, seed: i64) -> Self {
        Self::new(resolver, obfuscate_seed(seed))
    }

    pub const fn zoom_seed(&self) -> i64 {
        self.zoom_seed
    }

    pub fn with_different_source<S>(&self, resolver: S) -> BiomeManager<S> {
        BiomeManager::new(resolver, self.zoom_seed)
    }

    pub fn quart_at(&self, block: BlockPos) -> BlockPos {
        let offset = block.map(|n| n.wrapping_sub(2));
        let parent = offset.map(|n| n >> 2);
        let fractions = offset.map(|n| f64::from(n & 3) / 4.0);
        let mut selected = parent;
        let mut minimum = f64::INFINITY;
        for i in 0..8 {
            let bits = [i >> 2, (i >> 1) & 1, i & 1];
            let corner = std::array::from_fn(|k| parent[k] + bits[k]);
            let [dx, dy, dz]: Vec3 = std::array::from_fn(|k| fractions[k] - f64::from(bits[k]));
            let lower = |distance: f64| square((distance.abs() - 0.450_000_000_1).max(0.0));
            let (ly, lz) = (lower(dy), lower(dz));
            if i != 0 && minimum <= lower(dx) + ly + lz {
                continue;
            }
            let mut state = mix_corner(self.zoom_seed, corner);
            let x = square(dx + fiddle(state));
            if i != 0 && minimum <= x + ly + lz {
                continue;
            }
            state = mix(state, self.zoom_seed);
            let y = square(dy + fiddle(state));
            if i != 0 && minimum <= x + y + lz {
                continue;
            }
            state = mix(state, self.zoom_seed);
            let next = x + y + square(dz + fiddle(state));
            if minimum > next {
                minimum = next;
                selected = corner;
            }
        }
        selected
    }
}

impl<R: BiomeResolver> BiomeManager<R> {
    pub fn get_biome(&mut self, block: BlockPos) -> R::Biome {
        self.resolver.noise_biome(self.quart_at(block))
    }

    pub fn get_noise_biome_at_position(&mut self, position: Vec3) -> R::Biome {
        self.get_noise_biome_at_block(position.map(|n| n.floor() as i32))
    }

    pub fn get_noise_biome_at_block(&mut self, block: BlockPos) -> R::Biome {
        self.get_noise_biome_at_quart(block.map(|n| n >> 2))
    }

    pub fn get_noise_biome_at_quart(&mut self, quart: BlockPos) -> R::Biome {
        self.resolver.noise_biome(quart)
    }
}

pub fn obfuscate_seed(seed: i64) -> i64 {
    let [a, b, c, d, e, f, g, h, ..] = crate::crypto::sha256(&seed.to_le_bytes());
    i64::from_le_bytes([a, b, c, d, e, f, g, h])
}

fn mix(state: i64, salt: i64) -> i64 {
    state
        .wrapping_mul(
            state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407),
        )
        .wrapping_add(salt)
}

fn mix_corner(seed: i64, corner: BlockPos) -> i64 {
    corner
        .into_iter()
        .cycle()
        .take(6)
        .fold(seed, |state, salt| mix(state, i64::from(salt)))
}

fn fiddle(state: i64) -> f64 {
    (((state >> 24) & 1023) - 512) as f64 * (0.9 / 1024.0)
}
fn square(value: f64) -> f64 {
    value * value
}

pub fn get_fiddled_distance(seed: i64, corner: BlockPos, [dx, dy, dz]: Vec3) -> f64 {
    let x = mix_corner(seed, corner);
    let y = mix(x, seed);
    let z = mix(y, seed);
    square(dz + fiddle(z)) + square(dy + fiddle(y)) + square(dx + fiddle(x))
}

pub struct BiomeSources;

impl BiomeSources {
    pub const FIXED: &str = "minecraft:fixed";
    pub const MULTI_NOISE: &str = "minecraft:multi_noise";
    pub const CHECKERBOARD: &str = "minecraft:checkerboard";
    pub const THE_END: &str = "minecraft:the_end";
    pub const ALL: [&str; 4] = [
        Self::FIXED,
        Self::MULTI_NOISE,
        Self::CHECKERBOARD,
        Self::THE_END,
    ];

    pub fn bootstrap(mut register: impl FnMut(&'static str)) {
        for source in Self::ALL {
            register(source);
        }
    }
}

pub trait BiomeSource: BiomeResolver {
    fn source_key(&self) -> &'static str;
    fn possible_biomes(&self) -> Vec<Self::Biome>;

    fn find_biome_horizontal(
        &mut self,
        origin: BlockPos,
        search_radius: i32,
        options: HorizontalSearch,
        mut allowed: impl FnMut(&Self::Biome) -> bool,
        mut random_below: impl FnMut(u64) -> u64,
    ) -> Option<(BlockPos, Self::Biome)> {
        let step = usize::try_from(options.step_quarts)
            .ok()
            .filter(|&n| n != 0)?;
        let radius = search_radius >> 2;
        if radius < 0 {
            return None;
        }
        let center = origin.map(|n| n >> 2);
        let mut result = None;
        let mut count = 0;
        for ring in (if options.closest { 0 } else { radius }..=radius).step_by(step) {
            let z_start = if options.positive_z_only { 0 } else { -ring };
            for z in (z_start..=ring).step_by(step) {
                for x in (-ring..=ring).step_by(step) {
                    if options.closest && x.abs() != ring && z.abs() != ring {
                        continue;
                    }
                    let quart = [
                        center[0].wrapping_add(x),
                        center[1],
                        center[2].wrapping_add(z),
                    ];
                    let biome = self.noise_biome(quart);
                    if allowed(&biome) {
                        count += 1;
                        let pos = [quart[0] << 2, origin[1], quart[2] << 2];
                        if options.closest {
                            return Some((pos, biome));
                        }
                        if result.is_none() || random_below(count) == 0 {
                            result = Some((pos, biome));
                        }
                    }
                }
            }
        }
        result
    }

    fn find_closest_biome_3d(
        &mut self,
        origin: BlockPos,
        radius: i32,
        horizontal: i32,
        vertical: i32,
        height: &impl LevelHeightAccessor,
        mut allowed: impl FnMut(&Self::Biome) -> bool,
    ) -> Option<(BlockPos, Self::Biome)>
    where
        Self::Biome: Eq + Hash,
    {
        if radius < 0 || horizontal <= 0 || vertical <= 0 {
            return None;
        }
        let candidates: HashSet<_> = self
            .possible_biomes()
            .into_iter()
            .filter(&mut allowed)
            .collect();
        if candidates.is_empty() {
            return None;
        }
        let range = height.min_y().saturating_add(1)..=height.max_y().saturating_add(1);
        if range.is_empty() {
            return None;
        }
        let sample_y = origin[1].clamp(*range.start(), *range.end());
        let sample_radius = i64::from(radius / horizontal);
        let mut column = [0_i64, 0];
        let mut direction = 0;
        let mut leg_length = 1_i64;
        let mut remaining = 1_i64;
        let mut leg_count = 0;
        let mut samples_left = (sample_radius as u64 * 2 + 1).pow(2);
        while samples_left != 0 {
            let [x, z] = std::array::from_fn(|i| {
                origin[i * 2].wrapping_add((column[i] * i64::from(horizontal)) as i32)
            });
            let mut offset = 0_i64;
            loop {
                let center = i64::from(sample_y);
                let mut any = false;
                for y in [
                    Some(center + offset),
                    (offset != 0).then_some(center - offset),
                ]
                .into_iter()
                .flatten()
                {
                    let Ok(y) = i32::try_from(y) else {
                        continue;
                    };
                    if !range.contains(&y) {
                        continue;
                    }
                    any = true;
                    let pos = [x, y, z];
                    let biome = self.noise_biome(pos.map(|n| n >> 2));
                    if candidates.contains(&biome) {
                        return Some((pos, biome));
                    }
                }
                if !any {
                    break;
                }
                offset += i64::from(vertical);
            }
            samples_left -= 1;
            let step = [[1, 0], [0, 1], [-1, 0], [0, -1]][direction];
            column[0] += step[0];
            column[1] += step[1];
            remaining -= 1;
            if remaining == 0 {
                direction = (direction + 1) & 3;
                leg_count += 1;
                if leg_count % 2 == 0 {
                    leg_length += 1;
                }
                remaining = leg_length;
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HorizontalSearch {
    pub step_quarts: i32,
    pub closest: bool,
    pub positive_z_only: bool,
}

impl Default for HorizontalSearch {
    fn default() -> Self {
        Self {
            step_quarts: 1,
            closest: false,
            positive_z_only: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CheckerboardColumnBiomeSource<B> {
    allowed: Vec<B>,
    scale: u8,
}

impl<B> CheckerboardColumnBiomeSource<B> {
    pub const DEFAULT_SCALE: u8 = 2;

    pub fn new(allowed: Vec<B>, scale: u8) -> Option<Self> {
        (!allowed.is_empty() && scale <= 62).then_some(Self { allowed, scale })
    }

    pub const fn scale(&self) -> u8 {
        self.scale
    }

    pub fn biome_at(&self, [x, _, z]: BlockPos) -> &B {
        let shift = u32::from((self.scale + 2) & 31);
        let sum = (x >> shift).wrapping_add(z >> shift);
        let index = i64::from(sum).rem_euclid(self.allowed.len() as i64);
        &self.allowed[index as usize]
    }
}

impl<B: Clone> BiomeResolver for CheckerboardColumnBiomeSource<B> {
    type Biome = B;
    fn noise_biome(&mut self, quart: BlockPos) -> B {
        self.biome_at(quart).clone()
    }
}

impl<B: Clone + Eq + Hash> BiomeSource for CheckerboardColumnBiomeSource<B> {
    fn source_key(&self) -> &'static str {
        BiomeSources::CHECKERBOARD
    }
    fn possible_biomes(&self) -> Vec<B> {
        let mut seen = HashSet::new();
        self.allowed
            .iter()
            .filter(|b| seen.insert(*b))
            .cloned()
            .collect()
    }
}

pub struct TheEndBiomeSource<B, E> {
    pub biomes: [B; 5],
    pub erosion: E,
}

impl<E> TheEndBiomeSource<&'static str, E> {
    pub fn vanilla(erosion: E) -> Self {
        Self {
            biomes: [
                keys::THE_END,
                keys::END_HIGHLANDS,
                keys::END_MIDLANDS,
                keys::SMALL_END_ISLANDS,
                keys::END_BARRENS,
            ],
            erosion,
        }
    }
}

impl<B: Clone, E: FnMut(BlockPos) -> f64> BiomeResolver for TheEndBiomeSource<B, E> {
    type Biome = B;

    fn noise_biome(&mut self, quart: BlockPos) -> B {
        let [x, y, z] = quart.map(|n| n << 2);
        let (cx, cz) = (x >> 4, z >> 4);
        let squared = i64::from(cx).pow(2) + i64::from(cz).pow(2);
        if squared <= 4096 {
            return self.biomes[0].clone();
        }
        let erosion = (self.erosion)([(cx << 4) + 8, y, (cz << 4) + 8]);
        let index = if erosion > 0.25 {
            1
        } else if erosion >= -0.0625 {
            2
        } else if erosion < -0.21875 {
            3
        } else {
            4
        };
        self.biomes[index].clone()
    }
}

impl<B: Clone + Eq + Hash, E: FnMut(BlockPos) -> f64> BiomeSource for TheEndBiomeSource<B, E> {
    fn source_key(&self) -> &'static str {
        BiomeSources::THE_END
    }
    fn possible_biomes(&self) -> Vec<B> {
        let mut seen = HashSet::new();
        self.biomes
            .iter()
            .filter(|b| seen.insert(*b))
            .cloned()
            .collect()
    }
}
