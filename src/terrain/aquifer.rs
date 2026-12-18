//! NoiseBasedAquifer. Per-volume caches retain the aquifer center locations,
//! water tables and preliminary surface heights while evaluating a chunk.
use super::*;
use crate::generation::InputCache;
use crate::region::ChunkPos;
use BaseBlock::*;
use graph::Id;
use std::sync::Arc;

pub(super) type SurfaceCache = InputCache<[i32; 16]>;
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BaseBlock {
    Air,
    Stone,
    Netherrack,
    Water,
    Lava,
    EndStone,
}

impl BaseBlock {
    pub fn name(self) -> &'static str {
        match self {
            Air => "minecraft:air",
            Stone => "minecraft:stone",
            Netherrack => "minecraft:netherrack",
            Water => "minecraft:water",
            Lava => "minecraft:lava",
            EndStone => "minecraft:end_stone",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BaseCell {
    pub block: BaseBlock,
    /// Mark this fluid for post-processing, as NoiseBasedChunkGenerator.doFill
    /// does after checking Aquifer.shouldScheduleFluidUpdate and fluid state.
    pub schedule_fluid_update: bool,
}

impl BaseCell {
    fn still(block: BaseBlock) -> Self {
        Self {
            block,
            schedule_fluid_update: false,
        }
    }
    fn fluid(block: BaseBlock, flag: bool) -> Self {
        Self {
            block,
            schedule_fluid_update: flag && matches!(block, Water | Lava),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Config {
    pub barrier: Id,
    pub flooded: Id,
    pub spread: Id,
    pub lava: Id,
    pub exclusion: Id,
    pub surface: Id,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Status {
    level: i32,
    fluid: BaseBlock,
}

impl Status {
    fn at(self, y: i32) -> BaseBlock {
        if y < self.level { self.fluid } else { Air }
    }
}

struct Center {
    pos: [i32; 3],
    status: Option<Status>,
}

pub(super) struct Aquifer<'a> {
    config: Config,
    eval: Evaluator<'a>,
    sea_level: i32,
    grid_origin: [i32; 3],
    side: usize,
    skip_above: i32,
    surface: HashMap<(i32, i32), i32>,
    shared_surface: Option<&'a SurfaceCache>,
    surface_tiles: HashMap<ChunkPos, Arc<[i32; 16]>>,
    centers: Vec<Center>,
}

const DRY: i32 = -2032 << 4;
const FLOW_THRESHOLD: f64 = 1. - (144. - 100.) / 25.;

fn similarity(a: i32, b: i32) -> f64 {
    1. - f64::from(b - a) / 25.
}

impl<'a> Aquifer<'a> {
    pub(super) fn new(
        owner: &'a TerrainSampler,
        config: Config,
        x: i32,
        z: i32,
        width: usize,
        shared_surface: Option<&'a SurfaceCache>,
    ) -> Self {
        let TerrainSettings {
            min_y,
            height,
            sea_level,
        } = owner.settings();
        // Full aligned chunks can overlap three columns of centers. A
        // single block column uses only two columns of centers per axis.
        let side = if width == 1 { 2 } else { 3 };
        let gx = x.wrapping_sub(5) >> 4;
        let gz = z.wrapping_sub(5) >> 4;
        let gy = (min_y + 1).div_euclid(12) - 1;
        let max_gy = (min_y + height as i32).div_euclid(12) + 1;
        let mut centers = Vec::with_capacity(side * side * (max_gy - gy + 1) as usize);
        for cy in gy..=max_gy {
            for cz in gz..gz + side as i32 {
                for cx in gx..gx + side as i32 {
                    let mut random = owner.aquifer_random.at(cx, cy, cz);
                    let pos = [
                        (cx << 4) + random.next_bounded(10),
                        cy * 12 + random.next_bounded(9),
                        (cz << 4) + random.next_bounded(10),
                    ];
                    centers.push(Center { pos, status: None });
                }
            }
        }
        let mut cache = Self {
            config,
            eval: Evaluator::new(owner),
            sea_level,
            grid_origin: [gx << 4, gy * 12, gz << 4],
            side,
            skip_above: 0,
            surface: HashMap::new(),
            shared_surface,
            surface_tiles: HashMap::new(),
            centers,
        };
        // Sample quart positions through the last possible center (+9).
        let mut max_surface = i32::MIN;
        let extent = (side as i32 - 1) * 4 + 2;
        for dz in 0..=extent {
            for dx in 0..=extent {
                let bx = (gx << 4).wrapping_add(dx * 4);
                let bz = (gz << 4).wrapping_add(dz * 4);
                max_surface = max_surface.max(cache.surface(bx, bz));
            }
        }
        cache.skip_above = ((max_surface + 8 + 12).div_euclid(12) + 1) * 12 + 10;
        cache
    }

    fn surface(&mut self, x: i32, z: i32) -> i32 {
        let mut sample = |x, z| {
            self.eval
                .sample(self.config.surface, [x, 0, z])
                .clamp(-4096., 4096.)
                .floor() as i32
        };
        if let Some(shared) = self.shared_surface {
            let pos = ChunkPos::new(x >> 4, z >> 4);
            let tile = self.surface_tiles.entry(pos).or_insert_with(|| {
                shared.get_or_insert(pos, || {
                    std::array::from_fn(|i| {
                        sample(
                            (pos.x << 4) + ((i & 3) as i32 * 4),
                            (pos.z << 4) + ((i >> 2) as i32 * 4),
                        )
                    })
                })
            });
            tile[((x & 12) >> 2) as usize + (z & 12) as usize]
        } else {
            let key = (x & !3, z & !3);
            *self
                .surface
                .entry(key)
                .or_insert_with(|| sample(key.0, key.1))
        }
    }

    fn global(&self, y: i32) -> Status {
        if y < -54 {
            Status {
                level: -54,
                fluid: Lava,
            }
        } else {
            Status {
                level: self.sea_level,
                fluid: Water,
            }
        }
    }

    fn status(&mut self, index: usize) -> Status {
        if let Some(existing) = self.centers[index].status {
            return existing;
        }
        let status = self.compute_status(self.centers[index].pos);
        self.centers[index].status = Some(status);
        status
    }

    fn compute_status(&mut self, [x, y, z]: [i32; 3]) -> Status {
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
        let global = self.global(y);
        let mut lowest = i32::MAX;
        let mut submerged = false;
        for (dx, dz) in OFFSETS {
            let center = dx == 0 && dz == 0;
            let surface = self.surface(x.wrapping_add(dx * 16), z.wrapping_add(dz * 16));
            let adjusted = surface + 8;
            if center && y - 12 > adjusted {
                return global;
            }
            if center || y + 12 > adjusted {
                let water = self.global(adjusted);
                if water.at(adjusted) != Air {
                    if y + 12 > adjusted {
                        return water;
                    }
                    submerged |= center;
                }
            }
            lowest = lowest.min(surface);
        }
        let level = self.fluid_level([x, y, z], global, lowest, submerged);
        let mut fluid = global.fluid;
        if level <= -10 && level != DRY && fluid != Lava {
            let cell = [x >> 6, y.div_euclid(40), z >> 6];
            if f64::from(self.eval.sample(self.config.lava, cell)).abs() > 0.3 {
                fluid = Lava;
            }
        }
        Status { level, fluid }
    }

    fn fluid_level(&mut self, p: [i32; 3], global: Status, lowest: i32, submerged: bool) -> i32 {
        if self.eval.sample(self.config.exclusion, p) > 0. {
            return DRY;
        }
        let [x, y, z] = p;
        let depth = if submerged {
            f64::from((lowest + 8 - y).clamp(0, 64)) / 64.
        } else {
            1.
        };
        let noise = f64::from(self.eval.sample(self.config.flooded, p)).clamp(-1., 1.);
        if noise > -0.3 + depth * (0.8 + 0.3) {
            global.level
        } else if noise > -0.8 + depth * (0.4 + 0.8) {
            let cell = [x >> 4, y.div_euclid(40), z >> 4];
            let spread = f64::from(self.eval.sample(self.config.spread, cell) * 10.);
            let level = cell[1] * 40 + 20 + (spread / 3.).floor() as i32 * 3;
            level.min(lowest)
        } else {
            DRY
        }
    }

    fn closest(&self, [x, y, z]: [i32; 3]) -> [(i32, usize); 4] {
        let [ox, oy, oz] = self.grid_origin;
        let ax = (x.wrapping_sub(5).wrapping_sub(ox) >> 4) as usize;
        let ay = ((y + 1 - oy) / 12) as usize;
        let az = (z.wrapping_sub(5).wrapping_sub(oz) >> 4) as usize;
        let mut closest = [(i32::MAX, 0); 4];
        // Equal distances favor the last visited center. The order X, Y, Z
        // is observable when two water tables have different levels.
        for cx in ax..=ax + 1 {
            for cy in ay - 1..=ay + 1 {
                for cz in az..=az + 1 {
                    let i = (cy * self.side + cz) * self.side + cx;
                    let [bx, by, bz] = self.centers[i].pos;
                    let dx = bx.wrapping_sub(x);
                    let dy = by - y;
                    let dz = bz.wrapping_sub(z);
                    let distance = dx * dx + dy * dy + dz * dz;
                    let [a, b, c, d] = closest;
                    let candidate = (distance, i);
                    closest = if distance <= a.0 {
                        [candidate, a, b, c]
                    } else if distance <= b.0 {
                        [a, candidate, b, c]
                    } else if distance <= c.0 {
                        [a, b, candidate, c]
                    } else if distance <= d.0 {
                        [a, b, c, candidate]
                    } else {
                        closest
                    };
                }
            }
        }
        closest
    }

    fn pressure(&mut self, p: [i32; 3], a: Status, b: Status) -> f64 {
        let y = p[1];
        if matches!((a.at(y), b.at(y)), (Water, Lava) | (Lava, Water)) {
            return 2.;
        }
        if a.level == b.level {
            return 0.;
        }
        let dy = f64::from(y) + 0.5 - f64::from(a.level + b.level) * 0.5;
        let edge = f64::from((a.level - b.level).abs()) * 0.5 - dy.abs();
        let gradient = if dy > 0. {
            edge / if edge > 0. { 1.5 } else { 2.5 }
        } else {
            (edge + 3.) / if edge + 3. > 0. { 3. } else { 10. }
        };
        let noise = if (-2.0..=2.0).contains(&gradient) {
            f64::from(self.eval.sample(self.config.barrier, p))
        } else {
            0.
        };
        2. * (noise + gradient)
    }

    pub(super) fn substance(&mut self, p: [i32; 3], density: f64) -> BaseCell {
        let y = p[1];
        let global = self.global(y).at(y);
        if y > self.skip_above || global == Lava {
            return BaseCell::still(global);
        }
        let [(da, ia), (db, ib), (dc, ic), (dd, id)] = self.closest(p);
        let a = self.status(ia);
        let block = a.at(y);
        let ab = similarity(da, db);
        if ab <= 0. {
            return BaseCell::fluid(block, ab >= FLOW_THRESHOLD && a != self.status(ib));
        }
        if block == Water && self.global(y - 1).at(y - 1) == Lava {
            return BaseCell::fluid(block, true);
        }
        let b = self.status(ib);
        if density + ab * self.pressure(p, a, b) > 0. {
            return BaseCell::still(Stone);
        }
        let c = self.status(ic);
        let ac = similarity(da, dc);
        let bc = similarity(db, dc);
        if (ac > 0. && density + ab * ac * self.pressure(p, a, c) > 0.)
            || (bc > 0. && density + ab * bc * self.pressure(p, b, c) > 0.)
        {
            return BaseCell::still(Stone);
        }
        let flows = a != b
            || (bc >= FLOW_THRESHOLD && b != c)
            || (ac >= FLOW_THRESHOLD
                && (a != c || (similarity(da, dd) >= FLOW_THRESHOLD && a != self.status(id))));
        BaseCell::fluid(block, flows)
    }
}

#[derive(Default)]
struct Scratch {
    density: Vec<f32>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::default();
}

impl TerrainSampler {
    /// Vanilla base generation before surface replacement and carvers.
    /// Same layout as density_chunk, Y contiguous, then X, then Z.
    pub fn base_chunk(&self, chunk_x: i32, chunk_z: i32) -> Vec<BaseCell> {
        self.base_volume(chunk_x << 4, chunk_z << 4, 16, None, None, None)
    }

    pub fn base_column(&self, x: i32, z: i32) -> Vec<BaseCell> {
        if let Some(column) = &self.flat_column {
            return column.clone();
        }
        self.base_volume(x, z, 1, None, None, None)
    }

    pub(super) fn base_height(&self, x: i32, z: i32, opaque: impl Fn(BaseBlock) -> bool) -> i32 {
        let shape = self.settings();
        let sampled;
        let column = if let Some(flat) = &self.flat_column {
            // FlatLevelSource caps the layer *index* at getMaxY(), while
            // getBaseColumn still supplies all layers up to the build depth.
            let cap = (shape.min_y + shape.height as i32).max(0) as usize;
            &flat[..cap.min(flat.len())]
        } else {
            sampled = self.base_column(x, z);
            &sampled[..]
        };
        column
            .iter()
            .rposition(|cell| opaque(cell.block))
            .map_or(shape.min_y, |i| shape.min_y + i as i32 + 1)
    }

    pub fn base_chunk_with_beardifier(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        beard: &super::structure::Beardifier,
    ) -> Vec<BaseCell> {
        self.base_chunk_with_blending(chunk_x, chunk_z, beard, None)
    }

    pub(super) fn base_chunk_with_blending(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        beard: &super::structure::Beardifier,
        blender: Option<&crate::worldgen_density::blending::Blender>,
    ) -> Vec<BaseCell> {
        self.base_volume(chunk_x << 4, chunk_z << 4, 16, Some(beard), blender, None)
    }

    pub(super) fn base_chunk_with_surface_cache(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        beard: &super::structure::Beardifier,
        blender: Option<&crate::worldgen_density::blending::Blender>,
        surface_cache: &SurfaceCache,
    ) -> Vec<BaseCell> {
        self.base_volume(
            chunk_x << 4,
            chunk_z << 4,
            16,
            Some(beard),
            blender,
            Some(surface_cache),
        )
    }

    fn base_volume(
        &self,
        x: i32,
        z: i32,
        width: usize,
        beard: Option<&super::structure::Beardifier>,
        blender: Option<&crate::worldgen_density::blending::Blender>,
        surface_cache: Option<&SurfaceCache>,
    ) -> Vec<BaseCell> {
        SCRATCH.with_borrow_mut(|scratch| {
            let density = &mut scratch.density;
            self.fill_volume(x, z, width, density);
            let settings @ TerrainSettings {
                min_y,
                height,
                sea_level,
            } = self.settings();
            if let Some(blender) = blender {
                for (col, values) in density.chunks_exact_mut(height).enumerate() {
                    let bx = x + (col % width) as i32;
                    let bz = z + (col / width) as i32;
                    for (dy, value) in values.iter_mut().enumerate() {
                        *value = blender.blend_density([bx, min_y + dy as i32, bz], *value);
                    }
                }
            }
            if let Some(adjustment) = beard {
                adjustment.apply(x, z, settings, density);
            }
            let mut aquifer = self
                .program
                .aquifer
                .map(|config| Aquifer::new(self, config, x, z, width, surface_cache));
            let solid = if aquifer.is_some() {
                Stone
            } else if self.islands.is_some() {
                EndStone
            } else {
                Netherrack
            };
            let mut out = vec![BaseCell::still(solid); density.len()];
            for (col, values) in density.chunks_exact(height).enumerate() {
                let bx = x.wrapping_add((col % width) as i32);
                let bz = z.wrapping_add((col / width) as i32);
                for (dy, &value) in values.iter().enumerate().rev() {
                    if value > 0. {
                        continue;
                    }
                    let y = min_y + dy as i32;
                    out[col * height + dy] = if let Some(cache) = &mut aquifer {
                        cache.substance([bx, y, bz], f64::from(value))
                    } else {
                        BaseCell::still(if y < sea_level { Lava } else { Air })
                    };
                }
            }
            out
        })
    }
}
