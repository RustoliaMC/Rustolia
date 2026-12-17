use super::grid::{Grid, Section};
use super::{AREA, Optics, VOLUME};
use std::cell::RefCell;

/// All ordinary steps cost at least one. Processing brighter levels first
/// means a cell can only be queued as a seed and once at a higher final
/// brightness. No priority heap or per-block map is needed.
#[derive(Default)]
struct Queue([Vec<u32>; 16]);

thread_local! {
    static QUEUES: RefCell<[Queue; 2]> = RefCell::default();
}

impl Queue {
    fn seed(&mut self, index: usize, value: u8) {
        if value > 1 {
            self.0[usize::from(value)].push(index as u32);
        }
    }

    fn propagate(&mut self, grid: &Grid, registry: &impl Optics, values: &mut [u8]) {
        for level in (2..=15_u8).rev() {
            // Every update is dimmer than its source, so it can only push
            // into a bucket below the one being drained.
            let (dimmer, pending) = self.0.split_at_mut(usize::from(level));
            for raw in pending[0].drain(..) {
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
                    if next > 1 {
                        dimmer[usize::from(next)].push(to as u32);
                    }
                }
            }
        }
    }
}

impl Grid {
    pub fn lights(&self, registry: &impl Optics, skylight: bool) -> (Vec<u8>, Option<Vec<u8>>) {
        QUEUES.with_borrow_mut(|[block, sky]| {
            if !skylight {
                return (self.block_light(registry, block), None);
            }
            // Borrow the buffers from the calling worker so a scoped helper
            // can run block light in parallel without losing its capacity.
            std::thread::scope(|scope| {
                let block = scope.spawn(|| self.block_light(registry, block));
                let sky = self.sky_light(registry, sky);
                (block.join().unwrap(), Some(sky))
            })
        })
    }

    fn block_light(&self, registry: &impl Optics, queue: &mut Queue) -> Vec<u8> {
        let mut light = vec![0; self.sections.len() * VOLUME];
        self.seed_block_light(&mut light, queue);
        queue.propagate(self, registry, &mut light);
        light
    }

    fn seed_block_light(&self, light: &mut [u8], queue: &mut Queue) {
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
                Section::Mixed { emits: false, .. } => {}
                Section::Mixed { cells, emits: true } => {
                    for (slot, cell) in cells.iter().enumerate() {
                        if cell.emission > 0 {
                            light[base + slot] = cell.emission;
                            queue.seed(base + slot, cell.emission);
                        }
                    }
                }
            }
        }
    }

    fn sky_light(&self, registry: &impl Optics, queue: &mut Queue) -> Vec<u8> {
        let mut light = vec![0; self.sections.len() * VOLUME];
        self.seed_sky_light(registry, &mut light, queue);
        queue.propagate(self, registry, &mut light);
        light
    }

    fn seed_sky_light(&self, registry: &impl Optics, light: &mut [u8], queue: &mut Queue) {
        let layers = self.stride / VOLUME;
        let mut heights = vec![[0_usize; AREA]; self.sections.len() / layers];
        // SkyStarLightEngine.tryPropagateSkylight tests the shape pair and
        // getLightDampening, including block overrides of that property.
        // Direct sky remains 15 until the first obstructed edge.
        for (chunk, (sections, heights)) in self
            .sections
            .chunks_exact(layers)
            .zip(&mut heights)
            .enumerate()
        {
            let base = chunk * self.stride;
            let top = sections
                .iter()
                .rposition(|s| !s.transparent())
                .map_or(0, |i| i + 1);
            light[base + top * VOLUME..base + self.stride].fill(15);

            let mut open = AREA;
            for layer in (0..top).rev() {
                if open == 0 {
                    break;
                }
                let base = base + layer * VOLUME;
                let section = &sections[layer];
                if section.transparent() {
                    // The top edge is the only edge in this section that
                    // can be occluded. A uniform unsided neighbor cannot
                    // obstruct that edge.
                    let check_edge =
                        !matches!(sections[layer + 1], Section::Uniform(cell) if !cell.sided);
                    if check_edge {
                        let top = base + VOLUME - AREA;
                        for (column, height) in heights.iter_mut().enumerate() {
                            if *height == 0
                                && self.cell(top + AREA + column).blocked(
                                    self.cell(top + column),
                                    0,
                                    registry,
                                )
                            {
                                *height = (layer + 1) * 16;
                                open -= 1;
                            }
                        }
                    }
                    let values = &mut light[base..base + VOLUME];
                    if open == AREA {
                        values.fill(15);
                    } else if open != 0 {
                        let direct = heights.map(|height| if height == 0 { 15 } else { 0 });
                        for row in values.as_chunks_mut::<AREA>().0 {
                            row.copy_from_slice(&direct);
                        }
                    }
                    continue;
                }

                for (column, height) in heights.iter_mut().enumerate() {
                    if *height != 0 {
                        continue;
                    }
                    let mut above = self.cell(base + VOLUME + column);
                    for y in (0..16).rev() {
                        let index = base + y * AREA + column;
                        let current = self.cell(index);
                        if current.opacity != 0 || above.blocked(current, 0, registry) {
                            *height = layer * 16 + y + 1;
                            open -= 1;
                            break;
                        }
                        light[index] = 15;
                        above = current;
                    }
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
    }
}
