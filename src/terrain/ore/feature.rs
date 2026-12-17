//! Both Java ore features share ordered block replacement and air checks.
//! A skipped air draw changes every subsequent attempt in this feature.
use super::*;
use crate::terrain::trig;
use std::f32::consts::PI;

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
        mut ocean_floor: impl FnMut(&mut W, i32, i32) -> i32,
        mut replace: impl FnMut(&mut W, &mut Random, [i32; 3]) -> bool,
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

        let [x, y, z] = origin;
        let direction = f64::from(random.next_float() * PI);
        let spread = self.size as f32 / 8.;
        let radius = ((self.size as f32 / 16. * 2. + 1.) / 2.).ceil() as i32;
        let dx = direction.sin() * f64::from(spread);
        let dz = direction.cos() * f64::from(spread);
        let y0 = f64::from(y + random.next_bounded(3) - 2);
        let y1 = f64::from(y + random.next_bounded(3) - 2);
        let extent = spread.ceil() as i32 + radius;
        let start = [x - extent, y - 2 - radius, z - extent];
        if !(x - extent..=x + extent)
            .any(|px| (z - extent..=z + extent).any(|pz| start[1] <= ocean_floor(grid, px, pz)))
        {
            return false;
        }
        let from = [f64::from(x) + dx, y0, f64::from(z) + dz];
        let to = [f64::from(x) - dx, y1, f64::from(z) - dz];
        let mut spheres = Vec::with_capacity(self.size as usize);
        for i in 0..self.size {
            let step = i as f32 / self.size as f32;
            let center =
                std::array::from_fn(|axis| from[axis] + f64::from(step) * (to[axis] - from[axis]));
            let scale = random.next_double() * f64::from(self.size) / 16.;
            let radius = (f64::from(trig::sin(PI * step) + 1.) * scale + 1.) / 2.;
            spheres.push(Sphere { center, radius });
        }
        remove_contained(&mut spheres);

        let width = 2 * extent;
        let height = 2 * (2 + radius);
        let mut tested = vec![false; (width * height * width) as usize];
        let mut changed = false;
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
                        if !std::mem::replace(&mut tested[bit as usize], true) {
                            changed |= replace(grid, random, [x, y, z]);
                        }
                    }
                }
            }
        }
        changed
    }
}

impl Ore {
    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, origin: [i32; 3]) -> bool {
        OreShape {
            size: self.size,
            scattered: self.scattered,
        }
        .visit(
            grid,
            random,
            origin,
            |grid, x, z| grid.ocean_floor_wg(x, z),
            |grid, random, p| {
                let before = grid.stats.blocks;
                self.replace(grid, random, p);
                grid.stats.blocks > before
            },
        )
    }

    fn replace(&self, grid: &mut Grid, random: &mut Random, pos: [i32; 3]) {
        let Some((chunk, cell)) = grid.index(pos) else {
            return;
        };
        let id = grid.chunks[chunk].cells.states[cell];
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
            grid.chunks[chunk].cells.states[cell] = *replacement;
            grid.stats.blocks += 1;
            grid.stats.neighbor_blocks += usize::from(chunk != grid.center);
            break;
        }
    }
}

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
