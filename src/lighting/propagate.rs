use super::grid::{Grid, Section};
use super::{AREA, Optics, VOLUME};

/// All ordinary steps cost at least one. Processing brighter levels first
/// means a cell can only be queued as a seed and once at a higher final
/// brightness. No priority heap or per-block map is needed.
#[derive(Default)]
struct Queue([Vec<u32>; 16]);

impl Queue {
    fn seed(&mut self, index: usize, value: u8) {
        if value > 1 {
            self.0[usize::from(value)].push(index as u32);
        }
    }

    fn propagate(mut self, grid: &Grid, registry: &impl Optics, values: &mut [u8]) {
        for level in (2..=15_u8).rev() {
            let pending = std::mem::take(&mut self.0[usize::from(level)]);
            for raw in pending {
                let from = raw as usize;
                if values[from] != level {
                    continue;
                }
                let source = grid.cell(from);
                for (face, neighbor) in grid.neighbors(from).into_iter().enumerate() {
                    let Some(to) = neighbor else { continue };
                    if values[to] >= level - 1 {
                        continue;
                    }
                    let target = grid.cell(to);
                    let next = level.saturating_sub(target.opacity.max(1));
                    if next <= values[to] || source.blocked(target, face as u8, registry) {
                        continue;
                    }
                    values[to] = next;
                    self.seed(to, next);
                }
            }
        }
    }
}

impl Grid {
    pub fn block_light(&self, registry: &impl Optics) -> Vec<u8> {
        let mut light = vec![0; self.sections.len() * VOLUME];
        let mut queue = Queue::default();
        for (section_index, section) in self.sections.iter().enumerate() {
            let base = section_index * VOLUME;
            match section {
                Section::Uniform(cell) if cell.emission == 0 => {}
                Section::Uniform(cell) => {
                    light[base..base + VOLUME].fill(cell.emission);
                    for index in base..base + VOLUME {
                        queue.seed(index, cell.emission);
                    }
                }
                Section::Mixed(cells) => {
                    for (slot, cell) in cells.iter().enumerate() {
                        if cell.emission > 0 {
                            light[base + slot] = cell.emission;
                            queue.seed(base + slot, cell.emission);
                        }
                    }
                }
            }
        }
        queue.propagate(self, registry, &mut light);
        light
    }

    pub fn sky_light(&self, registry: &impl Optics) -> Vec<u8> {
        let mut light = vec![0; self.sections.len() * VOLUME];
        let mut queue = Queue::default();
        let layers = self.stride / VOLUME;
        let mut heights = vec![[0_usize; AREA]; self.sections.len() / layers];
        // SkyStarLightEngine.tryPropagateSkylight tests the shape pair and
        // getLightDampening, including block overrides of that property.
        // Direct sky remains 15 until the first obstructed edge.
        for (chunk, sections) in self.sections.chunks_exact(layers).enumerate() {
            let base = chunk * self.stride;
            let top = sections
                .iter()
                .rposition(|s| !s.transparent())
                .map_or(0, |i| (i + 1) * 16);
            light[base + top * AREA..base + self.stride].fill(15);
            if top == 0 {
                continue;
            }
            for (column, height) in heights[chunk].iter_mut().enumerate() {
                let mut above = self.cell(base + top * AREA + column);
                for y in (0..top).rev() {
                    let index = base + y * AREA + column;
                    let current = self.cell(index);
                    if current.opacity != 0 || above.blocked(current, 0, registry) {
                        *height = y + 1;
                        break;
                    }
                    light[index] = 15;
                    above = current;
                }
            }
        }

        // Only direct-sky cells bordering shadow can increase other cells.
        // Enqueue side walls of height discontinuities and the lower face
        // above partially transparent blocks, skipping open sky in bulk.
        for (chunk, columns) in heights.iter().enumerate() {
            for (column, &low) in columns.iter().enumerate() {
                let base = chunk * self.stride + column;
                let mut high = low;
                for &other in self.neighbors(base)[2..].iter().flatten() {
                    high = high.max(heights[other / self.stride][other % AREA]);
                }
                if low == high && low > 0 && self.cell(base + (low - 1) * AREA).opacity < 15 {
                    high = low + 1;
                }
                for y in low..high {
                    queue.seed(base + y * AREA, 15);
                }
            }
        }
        queue.propagate(self, registry, &mut light);
        light
    }
}
