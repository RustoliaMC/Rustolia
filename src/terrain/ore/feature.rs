//! Both Java ore features share ordered block replacement and air checks.
//! A skipped air draw changes every subsequent attempt in this feature.
use super::*;
use crate::terrain::trig;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    f32::consts::PI,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct VeinKey {
    origin: [i32; 3],
    seed: [u64; 2],
    size: i32,
}

struct Vein {
    points: Box<[[i8; 3]]>,
    end_seed: [u64; 2],
    draws: i32,
}

#[derive(Default)]
struct Veins {
    entries: HashMap<VeinKey, Vein>,
    order: VecDeque<VeinKey>,
    points: usize,
}

impl Veins {
    fn insert(&mut self, key: VeinKey, vein: Vein) {
        while self.order.len() >= 16_384 || self.points + vein.points.len() > 1_000_000 {
            let old = self.order.pop_front().unwrap();
            self.points -= self.entries.remove(&old).unwrap().points.len();
        }
        self.points += vein.points.len();
        self.entries.insert(key, vein);
        self.order.push_back(key);
    }
}

thread_local! {
    static VEINS: RefCell<Veins> = RefCell::default();
}

const NEIGHBORS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

/// The vein geometry and random draw order are common to preview grids and
/// data-driven chunks. The caller owns the block predicates and writes.
pub(crate) struct OreShape {
    pub size: i32,
    pub scattered: bool,
}
impl OreShape {
    pub(crate) fn visit<W>(
        &self,
        grid: &mut W,
        random: &mut Random,
        origin: [i32; 3],
        ocean_floor: impl FnMut(&mut W, i32, i32) -> i32,
        replace: impl FnMut(&mut W, &mut Random, [i32; 3]) -> bool,
    ) -> bool {
        self.visit_with_veins(grid, random, origin, ocean_floor, replace, None)
    }

    fn visit_with_veins<W>(
        &self,
        grid: &mut W,
        random: &mut Random,
        origin: [i32; 3],
        mut ocean_floor: impl FnMut(&mut W, i32, i32) -> i32,
        mut replace: impl FnMut(&mut W, &mut Random, [i32; 3]) -> bool,
        veins: Option<&mut Veins>,
    ) -> bool {
        if self.scattered {
            for i in 0..random.next_bounded(self.size + 1) {
                let radius = i.min(7) as f32;
                let pos = origin.map(|axis| {
                    let delta = (random.next_float() - random.next_float()) * radius;
                    // Math.round(float) rounds ties toward positive infinity.
                    axis + (f64::from(delta) + 0.5).floor() as i32
                });
                replace(grid, random, pos);
            }
            return true;
        }

        let key = veins.as_ref().map(|_| VeinKey {
            origin,
            size: self.size,
            seed: random.state().source.seed,
        });
        let [x, y, z] = origin;
        let direction = f64::from(random.next_float() * PI);
        let spread = self.size as f32 / 8.;
        let radius = ((self.size as f32 / 16. * 2. + 1.) / 2.).ceil() as i32;
        let y0 = f64::from(y + random.next_bounded(3) - 2);
        let y1 = f64::from(y + random.next_bounded(3) - 2);
        let extent = spread.ceil() as i32 + radius;
        let start = [x - extent, y - 2 - radius, z - extent];
        if !(x - extent..=x + extent)
            .any(|px| (z - extent..=z + extent).any(|pz| start[1] <= ocean_floor(grid, px, pz)))
        {
            return false;
        }
        if let Some(vein) = veins
            .as_ref()
            .zip(key.as_ref())
            .and_then(|(cache, key)| cache.entries.get(key))
        {
            // Only candidate geometry is shared. Every block predicate,
            // exposure draw and write still runs on the current grid.
            let mut state = random.state();
            state.source.seed = vein.end_seed;
            state.count = state.count.wrapping_add(vein.draws);
            *random = Random::from_state(state).expect("valid vein random state");
            let mut changed = false;
            for &[dx, dy, dz] in &vein.points {
                changed |= replace(
                    grid,
                    random,
                    [x + i32::from(dx), y + i32::from(dy), z + i32::from(dz)],
                );
            }
            return changed;
        }
        let start_count = random.count();
        let dx = direction.sin() * f64::from(spread);
        let dz = direction.cos() * f64::from(spread);
        let from = [f64::from(x) + dx, y0, f64::from(z) + dz];
        let to = [f64::from(x) - dx, y1, f64::from(z) - dz];
        // Both ore codecs limit size to 64. The largest tested volume is
        // 26 by 14 by 26 at that size.
        let mut spheres = [Sphere {
            center: [0.; 3],
            radius: 0.,
        }; 64];
        let spheres = &mut spheres[..self.size as usize];
        for (i, sphere) in spheres.iter_mut().enumerate() {
            let step = i as f32 / self.size as f32;
            let center =
                std::array::from_fn(|axis| from[axis] + f64::from(step) * (to[axis] - from[axis]));
            let scale = random.next_double() * f64::from(self.size) / 16.;
            let radius = (f64::from(trig::sin(PI * step) + 1.) * scale + 1.) / 2.;
            *sphere = Sphere { center, radius };
        }
        remove_contained(spheres);
        let mut points = key.map(|_| Vec::with_capacity(self.size as usize * 2));
        let end = key.map(|_| {
            (
                random.state().source.seed,
                random.count().wrapping_sub(start_count),
            )
        });

        let width = 2 * extent;
        let height = 2 * (2 + radius);
        let mut tested = [0u64; (26usize * 14 * 26).div_ceil(64)];
        let mut changed = false;
        let [ox, oy, oz] = origin;
        for sphere in spheres.iter().filter(|s| s.radius >= 0.) {
            let [xx, yy, zz] = sphere.center;
            let r = sphere.radius;
            let axis = |v: f64, min: i32| {
                let low = ((v - r).floor() as i32).max(min);
                low..=((v + r).floor() as i32).max(low)
            };
            for x in axis(xx, start[0]) {
                let dx = (f64::from(x) + 0.5 - xx) / r;
                if dx * dx >= 1. {
                    continue;
                }
                for y in axis(yy, start[1]) {
                    let dy = (f64::from(y) + 0.5 - yy) / r;
                    let dxy = dx * dx + dy * dy;
                    if dxy >= 1. {
                        continue;
                    }
                    for z in axis(zz, start[2]) {
                        let dz = (f64::from(z) + 0.5 - zz) / r;
                        if dxy + dz * dz >= 1. {
                            continue;
                        }
                        let bit =
                            x - start[0] + (y - start[1]) * width + (z - start[2]) * width * height;
                        let bit = bit as usize;
                        let mask = 1u64 << (bit % 64);
                        let word = &mut tested[bit / 64];
                        if *word & mask == 0 {
                            *word |= mask;
                            if let Some(points) = &mut points {
                                points.push([(x - ox) as i8, (y - oy) as i8, (z - oz) as i8]);
                            }
                            changed |= replace(grid, random, [x, y, z]);
                        }
                    }
                }
            }
        }
        if let (Some(veins), Some(key), Some(points), Some((end_seed, draws))) =
            (veins, key, points, end)
        {
            veins.insert(
                key,
                Vein {
                    points: points.into_boxed_slice(),
                    end_seed,
                    draws,
                },
            );
        }
        changed
    }
}

impl Ore {
    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, origin: [i32; 3]) -> bool {
        VEINS.with_borrow_mut(|veins| {
            OreShape {
                size: self.size,
                scattered: self.scattered,
            }
            .visit_with_veins(
                grid,
                random,
                origin,
                |grid, x, z| grid.ocean_floor(x, z),
                |grid, random, p| self.replace(grid, random, p),
                Some(veins),
            )
        })
    }

    fn replace(&self, grid: &mut Grid, random: &mut Random, pos: [i32; 3]) -> bool {
        let Some((chunk, cell)) = grid.index(pos) else {
            return false;
        };
        let id = grid.chunks[chunk].state(cell);
        let block = grid.decorator.states[id as usize].block;
        let [x, y, z] = pos;
        for (rule, replacement) in &self.targets {
            if !rule.matches(block, y) {
                continue;
            }
            if self.discard > 0.
                && (self.discard >= 1. || random.next_float() < self.discard)
                && NEIGHBORS
                    .iter()
                    .any(|&[dx, dy, dz]| grid.air([x + dx, y + dy, z + dz]))
            {
                continue;
            }
            grid.chunks[chunk].write_state(cell, *replacement);
            grid.invalidate_plant_tops(chunk, cell, id, *replacement);
            if grid.decorator.states[id as usize].motion
                != grid.decorator.states[*replacement as usize].motion
            {
                // The current source keeps its existing ore heightmap.
                // A later source must observe any change to the column.
                grid.next_source_floor
                    .push((chunk, cell / grid.decorator.height));
            }
            grid.stats.blocks += 1;
            grid.stats.neighbor_blocks += usize::from(chunk != grid.center);
            return true;
        }
        false
    }
}

#[derive(Clone, Copy)]
struct Sphere {
    center: [f64; 3],
    radius: f64,
}

fn remove_contained(spheres: &mut [Sphere]) {
    for i in 0..spheres.len() {
        let (left, right) = spheres.split_at_mut(i + 1);
        let a = &mut left[i];
        if a.radius <= 0. {
            continue;
        }
        for b in right.iter_mut().filter(|s| s.radius > 0.) {
            let [dx, dy, dz] = std::array::from_fn(|axis| a.center[axis] - b.center[axis]);
            let dr = a.radius - b.radius;
            if dr * dr > dx * dx + dy * dy + dz * dz {
                // Keep the inner loop running even when a has been removed.
                if dr > 0. {
                    b.radius = -1.;
                } else {
                    a.radius = -1.;
                }
            }
        }
    }
}
