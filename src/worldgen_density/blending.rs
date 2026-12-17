//! Blend old chunk border samples into new terrain and biomes.
use super::DensityVolume;
use super::sampler::{Sampler, sampler};
use crate::{
    noise::{Noise, NoiseStack, NormalNoise},
    phys::{BlockPos, Direction},
    random::XoroshiroRandomSource,
    registry::RegistrySnapshot,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

const BORDER: [[i32; 2]; 16] = [
    [3, 0],
    [2, 0],
    [1, 0],
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [0, 4],
    [1, 4],
    [2, 4],
    [3, 4],
    [4, 4],
    [4, 3],
    [4, 2],
    [4, 1],
    [4, 0],
];
const NO_VALUE: f32 = f32::MAX;
const SURFACE_BLOCKS: [&str; 11] = [
    "podzol",
    "gravel",
    "grass_block",
    "stone",
    "coarse_dirt",
    "sand",
    "red_sand",
    "mycelium",
    "snow_block",
    "terracotta",
    "dirt",
];

fn shift_noise() -> &'static NoiseStack {
    static SHIFT: OnceLock<NoiseStack> = OnceLock::new();
    SHIFT.get_or_init(|| {
        NormalNoise::create_parity(-3, &[1., 1., 1., 0.])
            .unwrap()
            .create(&mut XoroshiroRandomSource::new(42))
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackedBlendingData {
    pub min_section: i32,
    pub max_section: i32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_heights"
    )]
    pub heights: Option<[f32; 16]>,
}

fn lenient_heights<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<[f32; 16]>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let Some(values) = value.as_array() else {
        return Ok(None);
    };
    let Some(heights) = values
        .iter()
        .map(|value| value.as_f64().map(|v| v as f32))
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    heights
        .try_into()
        .map(Some)
        .map_err(|_| serde::de::Error::custom("heights has to be of length 16"))
}

/// Read the chunk data needed during blending, using chunk-local X and Z.
pub trait BlendingChunk {
    fn world_surface(&self, x: i32, z: i32) -> Option<i32>;
    fn block_id(&self, pos: BlockPos) -> &str;
    fn is_ground(&self, pos: BlockPos) -> bool;
    fn noise_biome(&self, quart: BlockPos) -> String;
}

#[derive(Clone)]
pub struct BlendingData {
    min_section: i32,
    max_section: i32,
    heights: [f32; 16],
    densities: [Option<Vec<f32>>; 16],
    biomes: [Option<Vec<String>>; 16],
    calculated: bool,
}

impl BlendingData {
    pub fn unpack(packed: PackedBlendingData) -> Self {
        Self {
            min_section: packed.min_section,
            max_section: packed.max_section,
            heights: packed.heights.unwrap_or([NO_VALUE; 16]),
            densities: Default::default(),
            biomes: Default::default(),
            calculated: false,
        }
    }

    pub fn pack(&self) -> PackedBlendingData {
        PackedBlendingData {
            min_section: self.min_section,
            max_section: self.max_section,
            heights: self
                .heights
                .iter()
                .any(|&height| height != NO_VALUE)
                .then_some(self.heights),
        }
    }

    pub fn min_y(&self) -> i32 {
        self.min_section * 16
    }
    pub fn max_y(&self) -> i32 {
        self.max_section * 16 - 1
    }
    fn min_cell(&self) -> i32 {
        self.min_section * 2
    }
    fn cell_index(&self, y: i32) -> usize {
        (y - self.min_cell() - 1) as usize
    }

    pub fn height(&self, x: i32, z: i32) -> Option<f32> {
        let value = self.heights[BORDER.iter().position(|p| *p == [x, z])?];
        (value != NO_VALUE).then_some(value)
    }

    pub fn density(&self, [x, y, z]: BlockPos) -> Option<f32> {
        if y == self.min_cell() {
            return Some(0.1);
        }
        let index = BORDER.iter().position(|p| *p == [x, z])?;
        Some(*self.densities[index].as_ref()?.get(self.cell_index(y))? * 0.1)
    }

    pub fn side_by_generation_age(
        chunk: [i32; 2],
        old: bool,
        mut is_old: impl FnMut([i32; 2]) -> bool,
    ) -> Vec<[i32; 2]> {
        NEIGHBORS
            .into_iter()
            .filter(|[x, z]| is_old([chunk[0] + x, chunk[1] + z]) == old)
            .collect()
    }

    pub fn calculate_data(&mut self, chunk: &impl BlendingChunk, new_sides: &[[i32; 2]]) {
        if self.calculated {
            return;
        }
        let [north, west, east, south, nw, ne, se] =
            [[0, -1], [-1, 0], [1, 0], [0, 1], [-1, -1], [1, -1], [1, 1]]
                .map(|p| new_sides.contains(&p));
        for (index, [x, z]) in BORDER.into_iter().enumerate() {
            let active = match (x, z) {
                (0, 0) => north || west || nw,
                (4, 0) => east && ne,
                (4, 4) => east && south && se,
                (4, _) => east,
                (_, 4) => south,
                (0, _) => west,
                (_, 0) => north,
                _ => false,
            };
            if active {
                self.calculate_column(index, chunk, (x * 4).min(15), (z * 4).min(15));
            }
        }
        self.calculated = true;
    }

    fn calculate_column(&mut self, index: usize, chunk: &impl BlendingChunk, x: i32, z: i32) {
        if self.heights[index] == NO_VALUE {
            let mut y = chunk
                .world_surface(x, z)
                .unwrap_or(self.max_y())
                .min(self.max_y());
            while y > self.min_y() {
                let block = chunk.block_id([x, y, z]);
                if SURFACE_BLOCKS.contains(&block.strip_prefix("minecraft:").unwrap_or(block)) {
                    break;
                }
                y -= 1;
            }
            self.heights[index] = y.max(self.min_y()) as f32;
        }
        let count = (self.max_section - self.min_section).max(0) as usize * 2;
        let mut density = vec![-1.; count];
        let mut y = self.max_y() + 1;
        let mut read = |count| {
            (0..count).fold(0., |sum, _| {
                y -= 1;
                sum + if chunk.is_ground([x, y, z]) { 1. } else { -1. }
            })
        };
        let mut last = read(7);
        for cell in (0..count.saturating_sub(1)).rev() {
            let one = read(1);
            let current = read(7);
            density[cell] = (last + one + current) / 15.;
            last = current;
        }
        let height = self.heights[index].floor() as i32;
        let surface = self.cell_index(height.div_euclid(8));
        if surface < count.saturating_sub(1) {
            let in_cell = (height as f32 + 0.5) % 8. / 8.;
            let amplitude = (1. - in_cell) / in_cell;
            let limit = amplitude.max(1.) * 0.25;
            density[surface + 1] = -amplitude / limit;
            density[surface] = 1. / limit;
        }
        self.densities[index] = Some(density);
        self.biomes[index] = Some(
            (self.min_section * 4..self.max_section * 4)
                .map(|y| chunk.noise_biome([x >> 2, y, z >> 2]))
                .collect(),
        );
    }

    pub fn for_each_border_tick(
        &self,
        chunk_origin: [i32; 2],
        old: bool,
        different_sides: &[Direction],
        mut motion_blocking: impl FnMut(i32, i32) -> i32,
        mut needs_tick: impl FnMut(BlockPos) -> bool,
        mut mark: impl FnMut(BlockPos),
    ) {
        let mut tick = |x, y, z| {
            let p = [chunk_origin[0] + x, y, chunk_origin[1] + z];
            if needs_tick(p) {
                mark(p);
            }
        };
        if old {
            for x in 0..16 {
                for z in 0..16 {
                    for y in [
                        self.min_y() - 1,
                        self.min_y(),
                        self.max_y(),
                        self.max_y() + 1,
                    ] {
                        tick(x, y, z);
                    }
                }
            }
        }
        for &direction in different_sides {
            if matches!(direction, Direction::Up | Direction::Down) {
                continue;
            }
            let min_x = if direction == Direction::East { 15 } else { 0 };
            let max_x = if direction == Direction::West { 0 } else { 15 };
            let min_z = if direction == Direction::South { 15 } else { 0 };
            let max_z = if direction == Direction::North { 0 } else { 15 };
            for x in min_x..=max_x {
                for z in min_z..=max_z {
                    for y in self.min_y()..=self.max_y().min(motion_blocking(x, z)) {
                        tick(x, y, z);
                    }
                }
            }
        }
    }
}

const NEIGHBORS: [[i32; 2]; 8] = [
    [0, -1],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, 1],
    [-1, 1],
    [-1, 0],
    [-1, -1],
];

#[derive(Clone, Default)]
pub struct Blender {
    data: BTreeMap<[i32; 2], Arc<BlendingData>>,
    height_order: Vec<[i32; 2]>,
    density_order: Vec<[i32; 2]>,
    carving: Vec<([i32; 2], Arc<BlendingData>)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlendingOutput {
    pub alpha: f32,
    pub offset: f32,
}

impl Blender {
    pub const CONTEXT_KEY: &'static str = "minecraft:blender";
    pub const ALPHA_KEY: &'static str = "minecraft:blender/alpha";
    pub const OFFSET_KEY: &'static str = "minecraft:blender/offset";

    pub fn around(
        center: [i32; 2],
        mut data: impl FnMut([i32; 2]) -> Option<Arc<BlendingData>>,
    ) -> Self {
        let mut result = Self::default();
        for dx in -7..=7 {
            for dz in -7..=7 {
                if dx * dx + dz * dz > 64 {
                    continue;
                }
                let pos = [center[0] + dx, center[1] + dz];
                if let Some(entry) = data(pos) {
                    result.height_order.push(pos);
                    if (-1..=1).contains(&dx) && (-1..=1).contains(&dz) {
                        result.density_order.push(pos);
                    }
                    result.data.insert(pos, entry);
                }
            }
        }
        for offset in std::iter::once([0, 0]).chain(NEIGHBORS) {
            let pos = [center[0] + offset[0], center[1] + offset[1]];
            if let Some(entry) = result.data.get(&pos).cloned().or_else(|| data(pos)) {
                result.carving.push((offset, entry));
            }
        }
        result.height_order = fastutil_order(&result.height_order);
        result.density_order = fastutil_order(&result.density_order);
        result
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty() && self.carving.is_empty()
    }

    fn fixed(
        &self,
        x: i32,
        z: i32,
        get: impl Fn(&BlendingData, i32, i32) -> Option<f32>,
    ) -> Option<f32> {
        let [cx, cz] = [x >> 2, z >> 2];
        let [min_x, min_z] = [x & 3 == 0, z & 3 == 0];
        [
            ([cx, cz], true),
            ([cx - 1, cz - 1], min_x && min_z),
            ([cx - 1, cz], min_x),
            ([cx, cz - 1], min_z),
        ]
        .into_iter()
        .filter(|entry| entry.1)
        .find_map(|([cx, cz], _)| {
            self.data
                .get(&[cx, cz])
                .and_then(|d| get(d, x - cx * 4, z - cz * 4))
        })
    }

    pub fn blend_offset_and_factor(&self, x: i32, z: i32) -> BlendingOutput {
        let [x, z] = [x >> 2, z >> 2];
        if let Some(height) = self.fixed(x, z, BlendingData::height) {
            return BlendingOutput {
                alpha: 0.,
                offset: height_to_offset(f64::from(height)) as f32,
            };
        }
        let mut weighted = Weighted::default();
        for &[cx, cz] in &self.height_order {
            let data = &self.data[&[cx, cz]];
            for (i, [dx, dz]) in BORDER.into_iter().enumerate() {
                if data.heights[i] != NO_VALUE {
                    let distance = length([x - cx * 4 - dx, 0, z - cz * 4 - dz]);
                    if distance <= 27. {
                        weighted.add(distance, data.heights[i]);
                    }
                }
            }
        }
        let Some((distance, height)) = weighted.result() else {
            return BlendingOutput {
                alpha: 1.,
                offset: 0.,
            };
        };
        let a = (distance / 28.).clamp(0., 1.);
        BlendingOutput {
            alpha: (3. * a * a - 2. * a * a * a) as f32,
            offset: height_to_offset(height) as f32,
        }
    }

    pub fn blend_density(&self, [x, y, z]: BlockPos, value: f32) -> f32 {
        let [x, y, z] = [x >> 2, y / 8, z >> 2];
        if let Some(density) = self.fixed(x, z, |d, x, z| d.density([x, y, z])) {
            return density;
        }
        let mut weighted = Weighted::default();
        for &[cx, cz] in &self.density_order {
            let data = &self.data[&[cx, cz]];
            for (i, [dx, dz]) in BORDER.into_iter().enumerate() {
                if let Some(column) = &data.densities[i] {
                    for sy in y - 1..y + 1 {
                        if let Some(sample) = column.get(data.cell_index(sy)) {
                            let distance = length([x - cx * 4 - dx, (y - sy) * 2, z - cz * 4 - dz]);
                            if distance <= 2. {
                                weighted.add(distance, *sample * 0.1);
                            }
                        }
                    }
                }
            }
        }
        weighted.result().map_or(value, |(distance, density)| {
            (density + (distance / 3.).clamp(0., 1.) * (f64::from(value) - density)) as f32
        })
    }

    pub fn blend_biome(&self, [x, y, z]: BlockPos) -> Option<&str> {
        let mut closest = f32::INFINITY;
        let mut biome = None;
        for &[cx, cz] in &self.height_order {
            let data = &self.data[&[cx, cz]];
            for (i, [dx, dz]) in BORDER.into_iter().enumerate() {
                if let Some(sample) = data.biomes[i]
                    .as_ref()
                    .and_then(|column| column.get((y - data.min_section * 4) as usize))
                    .filter(|sample| !sample.is_empty())
                {
                    let [dx, dz] = [(x - cx * 4 - dx) as f32, (z - cz * 4 - dz) as f32];
                    let distance = (dx * dx + dz * dz).sqrt();
                    if distance <= 27. && distance < closest {
                        closest = distance;
                        biome = Some(sample.as_str());
                    }
                }
            }
        }
        let biome = biome?;
        let shift = shift_noise().get(f64::from(x), 0., f64::from(z)) * 12.;
        (((closest + shift) / 28.).clamp(0., 1.) <= 0.5).then_some(biome)
    }

    pub fn resolve_biome(
        &self,
        quart: BlockPos,
        otherwise: impl FnOnce(BlockPos) -> String,
    ) -> String {
        self.blend_biome(quart)
            .map_or_else(|| otherwise(quart), str::to_owned)
    }

    pub(crate) fn blend_quart_biomes(
        &self,
        [cx, cz]: [i32; 2],
        min_section: i32,
        biomes: &mut [[u32; 64]],
        registry: &RegistrySnapshot,
    ) {
        for (section, row) in biomes.iter_mut().enumerate() {
            for (index, id) in row.iter_mut().enumerate() {
                let i = index as i32;
                let quart = [
                    cx * 4 + (i & 3),
                    (min_section + section as i32) * 4 + (i >> 4),
                    cz * 4 + ((i >> 2) & 3),
                ];
                if let Some(old) = self
                    .blend_biome(quart)
                    .and_then(|name| registry.id("minecraft:worldgen/biome", name))
                {
                    *id = old;
                }
            }
        }
    }

    pub fn blocks_carving(&self, [x, y, z]: BlockPos) -> bool {
        if self.carving.is_empty() {
            return false;
        }
        let [x, y, z] = [x, y, z].map(f64::from);
        let noise = shift_noise();
        let shifted = [
            x + 0.5 + f64::from(noise.get(x, y, z) * 4.),
            y + 0.5 + f64::from(noise.get(y, z, x) * 4.),
            z + 0.5 + f64::from(noise.get(z, x, y) * 4.),
        ];
        self.old_chunk_distance(shifted) < 4.
    }

    pub fn old_chunk_distance(&self, [x, y, z]: [f64; 3]) -> f64 {
        self.carving
            .iter()
            .map(|([dx, dz], d)| {
                let radius = f64::from((d.max_section - d.min_section) * 16) / 2.;
                let x = ((x - 8. - f64::from(*dx) * 16.).abs() - 8.).max(0.);
                let y = ((y - f64::from(d.min_y()) - radius).abs() - radius).max(0.);
                let z = ((z - 8. - f64::from(*dz) * 16.).abs() - 8.).max(0.);
                (x * x + y * y + z * z).sqrt()
            })
            .fold(f64::INFINITY, f64::min)
    }

    pub fn output_buffer(self: &Arc<Self>, volume: DensityVolume) -> OutputBuffer {
        let [x, _, z] = volume.origin().map(|v| v >> 2);
        let [end_x, _, end_z] = volume.max_block().map(|v| (v >> 2) + 1);
        let values = (z..=end_z)
            .flat_map(|z| (x..=end_x).map(move |x| self.blend_offset_and_factor(x * 4, z * 4)))
            .collect();
        OutputBuffer {
            blender: Arc::clone(self),
            min: [x, z],
            size: [end_x - x + 1, end_z - z + 1],
            values,
        }
    }
}

pub struct OutputBuffer {
    blender: Arc<Blender>,
    min: [i32; 2],
    size: [i32; 2],
    values: Vec<BlendingOutput>,
}

impl OutputBuffer {
    pub fn get(&self, x: i32, z: i32) -> BlendingOutput {
        let [dx, dz] = [(x >> 2) - self.min[0], (z >> 2) - self.min[1]];
        if dx >= 0 && dz >= 0 && dx < self.size[0] && dz < self.size[1] {
            self.values[(dz * self.size[0] + dx) as usize]
        } else {
            self.blender.blend_offset_and_factor(x, z)
        }
    }
    pub fn create_alpha_sampler(self: &Arc<Self>) -> Sampler {
        let data = Arc::clone(self);
        sampler(move |_, [x, _, z]| data.get(x, z).alpha)
    }
    pub fn create_offset_sampler(self: &Arc<Self>) -> Sampler {
        let data = Arc::clone(self);
        sampler(move |_, [x, _, z]| data.get(x, z).offset)
    }
}

struct Weighted {
    closest: f64,
    total: f64,
    sum: f64,
}
impl Default for Weighted {
    fn default() -> Self {
        Self {
            closest: f64::INFINITY,
            total: 0.,
            sum: 0.,
        }
    }
}
impl Weighted {
    fn add(&mut self, d: f64, value: f32) {
        self.closest = self.closest.min(d);
        let weight = 1. / (d * d * d * d);
        self.total += weight;
        self.sum += f64::from(value) * weight;
    }
    fn result(self) -> Option<(f64, f64)> {
        self.closest
            .is_finite()
            .then(|| (self.closest, self.sum / self.total))
    }
}

fn length([x, y, z]: BlockPos) -> f64 {
    f64::from(
        x.wrapping_mul(x)
            .wrapping_add(y.wrapping_mul(y))
            .wrapping_add(z.wrapping_mul(z)),
    )
    .sqrt()
}

fn height_to_offset(height: f64) -> f64 {
    let target = height + 0.5;
    let rem = (target % 8. + 8.) % 8.;
    (32. * (target - 128.) - 3. * (target - 120.) * rem + 3. * rem * rem)
        / (128. * (32. - 3. * rem))
}

// The Java chunk map visits key zero first, then occupied hash slots in reverse.
fn fastutil_order(insertions: &[[i32; 2]]) -> Vec<[i32; 2]> {
    if insertions.is_empty() {
        return Vec::new();
    }
    fn key([x, z]: [i32; 2]) -> u64 {
        u64::from(x as u32) | (u64::from(z as u32) << 32)
    }
    fn insert(table: &mut [Option<[i32; 2]>], pos: [i32; 2]) {
        let mixed = key(pos).wrapping_mul(0x9E3779B97F4A7C15);
        let mixed = mixed ^ (mixed >> 32);
        let mask = table.len() - 1;
        let mut slot = (mixed ^ (mixed >> 16)) as usize & mask;
        while table[slot].is_some() {
            slot = (slot + 1) & mask;
        }
        table[slot] = Some(pos);
    }
    let mut table = vec![None; 32];
    let mut zero = None;
    for (index, &pos) in insertions.iter().enumerate() {
        if pos == [0, 0] {
            zero = Some(pos);
        } else {
            insert(&mut table, pos);
        }
        if index >= table.len() * 3 / 4 {
            let mut larger = vec![None; table.len() * 2];
            for pos in table.into_iter().rev().flatten() {
                insert(&mut larger, pos);
            }
            table = larger;
        }
    }
    zero.into_iter()
        .chain(table.into_iter().rev().flatten())
        .collect()
}
