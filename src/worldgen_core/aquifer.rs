//! Aquifer center selection, pressure barriers and fluid tables.

use crate::{
    phys::BlockPos,
    random::{PositionalRandomFactory, RandomSource},
    registry::BlockState,
    terrain::BaseBlock,
    worldgen_density::{
        BoundDensitySampler, DensityFunction, DensitySamplerSet, DensityVolume, SamplerContext,
        sampler::Sampler,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub trait AquiferBlock: Clone + Eq {
    fn air() -> Self;
    fn lava() -> Self;
    fn is_air(&self) -> bool;
    fn is_lava(&self) -> bool;
    fn is_water(&self) -> bool;
}

impl AquiferBlock for BaseBlock {
    fn air() -> Self {
        Self::Air
    }
    fn lava() -> Self {
        Self::Lava
    }
    fn is_air(&self) -> bool {
        *self == Self::Air
    }
    fn is_lava(&self) -> bool {
        *self == Self::Lava
    }
    fn is_water(&self) -> bool {
        *self == Self::Water
    }
}

impl AquiferBlock for BlockState {
    fn air() -> Self {
        super::default_block("minecraft:air")
    }
    fn lava() -> Self {
        super::default_block("minecraft:lava")
    }
    fn is_air(&self) -> bool {
        matches!(
            self.name.as_str(),
            "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
        )
    }
    fn is_lava(&self) -> bool {
        self.name == "minecraft:lava"
    }
    fn is_water(&self) -> bool {
        self.name == "minecraft:water"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FluidStatus<B = BaseBlock> {
    pub level: i32,
    pub fluid: B,
}

impl<B: AquiferBlock> FluidStatus<B> {
    pub fn at(&self, y: i32) -> B {
        if y < self.level {
            self.fluid.clone()
        } else {
            B::air()
        }
    }
}

pub trait FluidPicker<B = BaseBlock> {
    fn pick(&self, pos: BlockPos) -> FluidStatus<B>;
}

impl<B, F: Fn(BlockPos) -> FluidStatus<B>> FluidPicker<B> for F {
    fn pick(&self, pos: BlockPos) -> FluidStatus<B> {
        self(pos)
    }
}

pub trait Aquifer<B = BaseBlock> {
    /// An absent result leaves the solid material to the caller.
    fn compute_substance(&mut self, pos: BlockPos, density: f64) -> Option<B>;
    fn should_schedule_fluid_update(&self) -> bool;
}

pub struct DisabledAquifer<P>(pub P);

impl<B: AquiferBlock, P: FluidPicker<B>> Aquifer<B> for DisabledAquifer<P> {
    fn compute_substance(&mut self, pos: BlockPos, density: f64) -> Option<B> {
        if density > 0.0 {
            None
        } else {
            Some(self.0.pick(pos).at(pos[1]))
        }
    }
    fn should_schedule_fluid_update(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AquiferConfig {
    pub barrier: DensityFunction,
    pub fluid_level_floodedness: DensityFunction,
    pub fluid_level_spread: DensityFunction,
    pub lava: DensityFunction,
    pub exclusion: DensityFunction,
    pub surface_level: DensityFunction,
}

#[derive(Clone)]
pub struct AquiferSamplers {
    pub barrier: Sampler,
    pub floodedness: Sampler,
    pub spread: Sampler,
    pub lava: Sampler,
    pub exclusion: Sampler,
    pub surface: Sampler,
}

impl AquiferConfig {
    pub fn bind<S: DensitySamplerSet>(
        &self,
        samplers: &mut S,
    ) -> Result<AquiferSamplers, S::Error> {
        Ok(AquiferSamplers {
            barrier: samplers.get(&self.barrier)?,
            floodedness: samplers.get(&self.fluid_level_floodedness)?,
            spread: samplers.get(&self.fluid_level_spread)?,
            lava: samplers.get(&self.lava)?,
            exclusion: samplers.get(&self.exclusion)?,
            surface: samplers.get(&self.surface_level)?,
        })
    }
}

#[derive(Clone)]
struct Center<B> {
    location: Option<BlockPos>,
    status: Option<FluidStatus<B>>,
}

pub struct NoiseBasedAquifer<'a, R, P, B = BaseBlock> {
    random: R,
    picker: P,
    samplers: AquiferSamplers,
    context: &'a mut SamplerContext,
    min_grid: BlockPos,
    size: [usize; 3],
    centers: Vec<Center<B>>,
    surfaces: HashMap<(i32, i32), i32>,
    skip_above_y: i32,
    schedule_update: bool,
    pub disable_fluid_generation: bool,
}

const DRY: i32 = -2032 << 4;
const FLOW_THRESHOLD: f64 = 1.0 - (144.0 - 100.0) / 25.0;

fn anchor([x, y, z]: BlockPos) -> BlockPos {
    [
        x.wrapping_sub(5) >> 4,
        y.wrapping_add(1).div_euclid(12),
        z.wrapping_sub(5) >> 4,
    ]
}

fn similarity(a: i32, b: i32) -> f64 {
    1.0 - f64::from(b.wrapping_sub(a)) / 25.0
}

fn floor(value: f32) -> i32 {
    let truncated = value as i32;
    if value < truncated as f32 {
        truncated.wrapping_sub(1)
    } else {
        truncated
    }
}

impl<'a, R: PositionalRandomFactory, B: AquiferBlock, P: FluidPicker<B>>
    NoiseBasedAquifer<'a, R, P, B>
{
    pub fn new(
        samplers: AquiferSamplers,
        context: &'a mut SamplerContext,
        random: R,
        volume: DensityVolume,
        picker: P,
    ) -> Self {
        let [min_x, min_y, min_z] = anchor(volume.origin());
        let [max_x, max_y, max_z] = anchor(volume.max_block());
        let min_grid = [min_x, min_y - 1, min_z];
        let size = [
            (max_x - min_x + 2) as usize,
            (max_y - min_y + 3) as usize,
            (max_z - min_z + 2) as usize,
        ];
        let surface_volume = DensityVolume::new(
            [4 * (size[0] - 1) + 3, 1, 4 * (size[2] - 1) + 3],
            [min_x << 4, 0, min_z << 4],
            [4, 1, 4],
        )
        .expect("valid aquifer surface volume");
        let buffer = BoundDensitySampler::new(samplers.surface.clone(), context)
            .sample_volume(surface_volume);
        let surfaces: HashMap<_, _> = surface_volume
            .blocks()
            .zip(buffer.values())
            .map(|([x, _, z], &value)| ((x, z), floor(value)))
            .collect();
        let max_surface = surfaces.values().copied().max().unwrap();
        let skip_above_y = (max_surface.wrapping_add(20).div_euclid(12) + 1) * 12 + 10;
        Self {
            random,
            picker,
            samplers,
            context,
            min_grid,
            size,
            surfaces,
            skip_above_y,
            centers: vec![
                Center {
                    location: None,
                    status: None
                };
                size.into_iter().product()
            ],
            schedule_update: false,
            disable_fluid_generation: false,
        }
    }

    fn closest(&mut self, pos: BlockPos) -> [(i32, usize); 4] {
        let [x, y, z] = anchor(pos);
        let [min_x, min_y, min_z] = self.min_grid;
        let mut nearest = [(i32::MAX, 0); 4];
        for gx in x..=x + 1 {
            for gy in y - 1..=y + 1 {
                for gz in z..=z + 1 {
                    let index = ((gy - min_y) as usize * self.size[2] + (gz - min_z) as usize)
                        * self.size[0]
                        + (gx - min_x) as usize;
                    let center = *self.centers[index].location.get_or_insert_with(|| {
                        let mut rng = self.random.at(gx, gy, gz);
                        let x = (gx << 4) + rng.next_bounded(10);
                        let y = gy * 12 + rng.next_bounded(9);
                        let z = (gz << 4) + rng.next_bounded(10);
                        // BlockPos stores signed coordinates in 26/12/26 bits.
                        [(x << 6) >> 6, (y << 20) >> 20, (z << 6) >> 6]
                    });
                    let distance = (0..3).fold(0i32, |total, axis| {
                        let delta = center[axis].wrapping_sub(pos[axis]);
                        total.wrapping_add(delta.wrapping_mul(delta))
                    });
                    // When distances tie, the later X/Y/Z candidate wins.
                    if let Some(slot) = nearest.iter().position(|&(d, _)| d >= distance) {
                        nearest.copy_within(slot..3, slot + 1);
                        nearest[slot] = (distance, index);
                    }
                }
            }
        }
        nearest
    }

    fn surface(&mut self, x: i32, z: i32) -> i32 {
        let (x, z) = (x & !3, z & !3);
        *self
            .surfaces
            .entry((x, z))
            .or_insert_with(|| floor(self.samplers.surface.sample_value(self.context, [x, 0, z])))
    }

    fn status(&mut self, index: usize) -> FluidStatus<B> {
        if let Some(status) = &self.centers[index].status {
            return status.clone();
        }
        let status = self.compute_fluid(self.centers[index].location.unwrap());
        self.centers[index].status = Some(status.clone());
        status
    }

    fn compute_fluid(&mut self, pos @ [x, y, z]: BlockPos) -> FluidStatus<B> {
        const OFFSETS: [(i32, i32); 13] = [
            (0, 0),
            (-2, -1),
            (-1, -1),
            (0, -1),
            (1, -1),
            (-3, 0),
            (-2, 0),
            (-1, 0),
            (1, 0),
            (-2, 1),
            (-1, 1),
            (0, 1),
            (1, 1),
        ];
        let global = self.picker.pick(pos);
        let mut lowest = i32::MAX;
        let mut submerged_at_center = false;
        for (dx, dz) in OFFSETS {
            let (sx, sz) = (x.wrapping_add(dx << 4), z.wrapping_add(dz << 4));
            let surface = self.surface(sx, sz);
            let adjusted_y = surface.wrapping_add(8);
            let center = dx == 0 && dz == 0;
            if center && y - 12 > adjusted_y {
                return global;
            }
            let pokes_above = y + 12 > adjusted_y;
            if center || pokes_above {
                let surface_fluid = self.picker.pick([sx, adjusted_y, sz]);
                if !surface_fluid.at(adjusted_y).is_air() {
                    if pokes_above {
                        return surface_fluid;
                    }
                    submerged_at_center |= center;
                }
            }
            lowest = lowest.min(surface);
        }
        let level = self.fluid_level(pos, &global, lowest, submerged_at_center);
        let mut fluid = global.fluid;
        if level <= -10 && level != DRY && !fluid.is_lava() {
            let cell = [x >> 6, y.div_euclid(40), z >> 6];
            if f64::from(self.samplers.lava.sample_value(self.context, cell)).abs() > 0.3 {
                fluid = B::lava();
            }
        }
        FluidStatus { level, fluid }
    }

    fn fluid_level(
        &mut self,
        pos @ [x, y, z]: BlockPos,
        global: &FluidStatus<B>,
        lowest: i32,
        submerged: bool,
    ) -> i32 {
        if self.samplers.exclusion.sample_value(self.context, pos) > 0.0 {
            return DRY;
        }
        let factor = if submerged {
            1.0 - f64::from(lowest.wrapping_add(8).wrapping_sub(y).clamp(0, 64)) / 64.0
        } else {
            0.0
        };
        let delta = (factor - 1.0) / (0.0 - 1.0);
        let noise =
            f64::from(self.samplers.floodedness.sample_value(self.context, pos)).clamp(-1.0, 1.0);
        if noise - (-0.3 + delta * (0.8 + 0.3)) > 0.0 {
            global.level
        } else if noise - (-0.8 + delta * (0.4 + 0.8)) > 0.0 {
            let cell = [x >> 4, y.div_euclid(40), z >> 4];
            let spread = f64::from(self.samplers.spread.sample_value(self.context, cell) * 10.0);
            let level = cell[1] * 40 + 20 + (spread / 3.0).floor() as i32 * 3;
            level.min(lowest)
        } else {
            DRY
        }
    }

    fn pressure(
        &mut self,
        pos: BlockPos,
        noise: &mut f64,
        a: &FluidStatus<B>,
        b: &FluidStatus<B>,
    ) -> f64 {
        let y = pos[1];
        let (first, second) = (a.at(y), b.at(y));
        if (first.is_water() && second.is_lava()) || (first.is_lava() && second.is_water()) {
            return 2.0;
        }
        if a.level == b.level {
            return 0.0;
        }
        let dy = f64::from(y) + 0.5 - f64::from(a.level.wrapping_add(b.level)) * 0.5;
        let edge = f64::from(a.level.wrapping_sub(b.level).wrapping_abs()) * 0.5 - dy.abs();
        let gradient = if dy > 0.0 {
            edge / if edge > 0.0 { 1.5 } else { 2.5 }
        } else {
            (edge + 3.0) / if edge + 3.0 > 0.0 { 3.0 } else { 10.0 }
        };
        let barrier = if (-2.0..=2.0).contains(&gradient) {
            if noise.is_nan() {
                *noise = f64::from(self.samplers.barrier.sample_value(self.context, pos));
            }
            *noise
        } else {
            0.0
        };
        2.0 * (barrier + gradient)
    }
}

impl<R: PositionalRandomFactory, B: AquiferBlock, P: FluidPicker<B>> Aquifer<B>
    for NoiseBasedAquifer<'_, R, P, B>
{
    fn compute_substance(&mut self, pos @ [x, y, z]: BlockPos, density: f64) -> Option<B> {
        self.schedule_update = false;
        if density > 0.0 {
            return None;
        }
        let global = self.picker.pick(pos).at(y);
        if y > self.skip_above_y {
            return Some(global);
        }
        if global.is_lava() {
            return Some(if self.disable_fluid_generation {
                B::air()
            } else {
                B::lava()
            });
        }
        let [(da, ia), (db, ib), (dc, ic), (dd, id)] = self.closest(pos);
        let a = self.status(ia);
        let fluid = a.at(y);
        let actual = if self.disable_fluid_generation {
            B::air()
        } else {
            fluid.clone()
        };
        let ab = similarity(da, db);
        if ab <= 0.0 {
            self.schedule_update = ab >= FLOW_THRESHOLD && a != self.status(ib);
            return Some(actual);
        }
        if fluid.is_water() && self.picker.pick([x, y - 1, z]).at(y - 1).is_lava() {
            self.schedule_update = true;
            return Some(actual);
        }
        let b = self.status(ib);
        let mut barrier_noise = f64::NAN;
        if density + ab * self.pressure(pos, &mut barrier_noise, &a, &b) > 0.0 {
            return None;
        }
        let c = self.status(ic);
        let ac = similarity(da, dc);
        let bc = similarity(db, dc);
        if (ac > 0.0 && density + ab * ac * self.pressure(pos, &mut barrier_noise, &a, &c) > 0.0)
            || (bc > 0.0
                && density + ab * bc * self.pressure(pos, &mut barrier_noise, &b, &c) > 0.0)
        {
            return None;
        }
        self.schedule_update = a != b
            || (bc >= FLOW_THRESHOLD && b != c)
            || (ac >= FLOW_THRESHOLD
                && (a != c || (similarity(da, dd) >= FLOW_THRESHOLD && a != self.status(id))));
        Some(actual)
    }

    fn should_schedule_fluid_update(&self) -> bool {
        self.schedule_update
    }
}
