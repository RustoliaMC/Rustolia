use super::*;
use graph::Node;

struct Lattice {
    index: usize,
    data: Vec<f32>,
    stride: usize,
    side: usize,
    width: usize,
    height: usize,
    offset: [usize; 2],
}

impl Lattice {
    /// InterpolatedFunction.fillCell blends in Z then X. In Y it adds a
    /// rounded float step repeatedly, which differs from a direct lerp.
    fn column(&self, x: usize, z: usize, out: &mut [f32]) {
        let x = x + self.offset[0];
        let z = z + self.offset[1];
        let tx = (x % self.width) as f32 / self.width as f32;
        let tz = (z % self.width) as f32 / self.width as f32;
        let base = (x / self.width + z / self.width * self.side) * self.stride;
        let plane = |level| {
            let line = |column| {
                let i = base + column * self.stride + level;
                lerp(tz, self.data[i], self.data[i + self.stride * self.side])
            };
            lerp(tx, line(0usize), line(1usize))
        };
        let mut low = plane(0usize);
        for (i, cell) in out.chunks_exact_mut(self.height).enumerate() {
            let high = plane(i + 1);
            let step = (high - low) / self.height as f32;
            for output in cell {
                *output = low;
                low += step;
            }
            low = high;
        }
    }
}

pub(super) struct GridEvaluator<'a> {
    grids: Vec<Lattice>,
    pub eval: Evaluator<'a>,
}

impl GridEvaluator<'_> {
    pub fn column(&mut self, x: usize, z: usize) {
        for grid in &self.grids {
            grid.column(x, z, self.eval.columns[grid.index].as_mut().unwrap());
        }
    }
}

impl TerrainSampler {
    /// MaterialRuleContext consumes a 16 by 1 by 16 volume. Its 16-wide
    /// interpolation grid needs just the four corners for the whole chunk.
    pub(super) fn surface_plane(&self, x: i32, z: i32) -> [i32; 256] {
        let id = self.program.surface;
        let mut eval = Evaluator::new(self);
        let floor = |v: f32| v.clamp(-4096., 4096.).floor() as i32;
        if let Node::Interpolate(input, 16, 1) = self.program.nodes[id] {
            let [a, b, c, d] = [
                [x, 0, z],
                [x + 16, 0, z],
                [x, 0, z + 16],
                [x + 16, 0, z + 16],
            ]
            .map(|p| eval.sample(input, p));
            std::array::from_fn(|i| {
                let tz = (i >> 4) as f32 / 16.;
                let tx = (i & 15) as f32 / 16.;
                floor(lerp(tx, lerp(tz, a, c), lerp(tz, b, d)))
            })
        } else {
            std::array::from_fn(|i| {
                floor(eval.sample(id, [x + (i as i32 & 15), 0, z + (i as i32 >> 4)]))
            })
        }
    }

    pub(super) fn grids(&self, x: i32, z: i32, width: usize, ore: bool) -> GridEvaluator<'_> {
        let TerrainSettings { min_y, height, .. } = self.settings();
        let mut eval = Evaluator::new(self);
        let mut grids = Vec::new();
        for (index, node) in self.program.nodes.iter().enumerate() {
            if (index >= self.program.ore_start) != ore {
                continue;
            }
            let Node::Interpolate(input, w, h) = node else {
                continue;
            };
            if *h == 1 {
                continue;
            }
            let side = width.div_ceil(*w as usize) + 1;
            let stride = 1 + height / *h as usize;
            let mut data = Vec::with_capacity(side * side * stride);
            for gz in 0..side {
                let bz = (z & -w).wrapping_add(gz as i32 * w);
                for gx in 0..side {
                    let bx = (x & -w).wrapping_add(gx as i32 * w);
                    for gy in 0..stride {
                        let by = min_y + gy as i32 * h;
                        data.push(eval.sample(*input, [bx, by, bz]));
                    }
                }
            }
            grids.push(Lattice {
                index,
                data,
                stride,
                side,
                width: *w as usize,
                height: *h as usize,
                offset: [x.rem_euclid(*w) as usize, z.rem_euclid(*w) as usize],
            });
        }
        eval.reset();
        eval.columns.resize(self.program.nodes.len(), None);
        for grid in &grids {
            eval.columns[grid.index] = Some(vec![0.; height]);
        }
        GridEvaluator { grids, eval }
    }

    pub(super) fn volume(&self, x: i32, z: i32, width: usize) -> Vec<f32> {
        let mut output = Vec::new();
        self.fill_volume(x, z, width, &mut output);
        output
    }

    pub(super) fn fill_volume(&self, x: i32, z: i32, width: usize, output: &mut Vec<f32>) {
        let TerrainSettings { min_y, height, .. } = self.settings();
        output.clear();
        output.reserve(width * width * height);
        let mut grid = self.grids(x, z, width, false);
        for dz in 0..width {
            for dx in 0..width {
                grid.column(dx, dz);
                for dy in 0..height {
                    output.push(grid.eval.sample(
                        self.program.density,
                        [
                            x.wrapping_add(dx as i32),
                            min_y + dy as i32,
                            z.wrapping_add(dz as i32),
                        ],
                    ));
                }
            }
        }
    }
}
