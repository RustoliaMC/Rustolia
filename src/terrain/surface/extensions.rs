//! Additional terrain above the initial noise surface, and banded clay.
use super::*;

pub(super) fn bands(
    mut source: impl RandomSource,
    [base, orange, yellow, brown, red, white, gray]: [u32; 7],
) -> [u32; 192] {
    let mut out = [base; 192];
    let mut i = 0;
    while i < 192 {
        i += source.next_bounded(5) as usize + 1;
        if i < 192 {
            out[i] = orange;
        }
        i += 1;
    }
    for (block, base_width) in [(yellow, 1), (brown, 2), (red, 1)] {
        let count = source.next_int_inclusive(6, 15);
        for _ in 0..count {
            let width = base_width + source.next_bounded(3) as usize;
            let start = source.next_bounded(192) as usize;
            out[start..(start + width).min(192)].fill(block);
        }
    }
    let count = source.next_int_inclusive(9, 15);
    let mut i = 0;
    for _ in 0..count {
        if i >= 192 {
            break;
        }
        out[i] = white;
        if i > 1 && source.next_boolean() {
            out[i - 1] = gray;
        }
        if i < 191 && source.next_boolean() {
            out[i + 1] = gray;
        }
        i += source.next_bounded(16) as usize + 4;
    }
    out
}

impl SurfaceSampler {
    fn extension(
        &self,
        noises: [usize; 3],
        x: f64,
        z: f64,
        scale: f64,
        roof_scale: f64,
    ) -> (f64, f64) {
        let [surface, pillar, roof] = noises;
        let sample = |noise: usize, scale: f64| self.noises[noise].get(x * scale, 0., z * scale);
        let strength = (f64::from(sample(surface, 1.)) * 8.25)
            .abs()
            .min(f64::from(sample(pillar, scale) * 15.));
        (strength, (f64::from(sample(roof, roof_scale)) * 1.5).abs())
    }

    pub(super) fn erode(&self, column: &mut [u32], x: i32, z: i32, start: i32) {
        let (strength, roof) = self.extension(self.pillars, f64::from(x), f64::from(z), 0.2, 0.75);
        if strength <= 0. {
            return;
        }
        let top = (64. + (strength * strength * 2.5).min((roof * 50.).ceil() + 24.)).floor() as i32;
        if start > top {
            return;
        }
        let len = ((top - self.settings().min_y + 1) as usize).min(column.len());
        let end = &mut column[..len];
        let stone = self.id(BaseBlock::Stone);
        for &state in end.iter().rev() {
            if state == stone {
                break;
            }
            if state == self.id(BaseBlock::Water) {
                return;
            }
        }
        for state in end.iter_mut().rev() {
            if *state != self.id(BaseBlock::Air) {
                break;
            }
            *state = stone;
        }
    }

    pub(super) fn freeze(&self, column: &mut [u32], pos: [i32; 3], min_surface: i32, biome: u32) {
        let [x, start, z] = pos;
        let (strength, roof) = self.extension(self.iceberg, f64::from(x), f64::from(z), 1.28, 1.17);
        if strength <= 1.8 {
            return;
        }
        let mut top = (strength * strength * 1.2).min((roof * 40.).ceil() + 14.);
        if self
            .temperature
            .at_sea_level(f64::from(x), f64::from(z), &self.biomes[biome as usize])
            > 0.1
        {
            top -= 2.;
        }
        if top <= 2. {
            return;
        }
        let TerrainSettings {
            min_y, sea_level, ..
        } = self.settings();
        let bottom = (f64::from(sea_level) - top - 7.) as i32;
        let top = (top + f64::from(sea_level)) as i32;
        // Frozen oceans are only present in the non-legacy presets.
        let Family::Modern(factory) = self.world else {
            return;
        };
        let mut random = factory.at(x, 0, z);
        let max_snow = 2 + random.next_bounded(4);
        let snow_height = sea_level + 18 + random.next_bounded(10);
        let mut depth = 0;
        for y in (min_surface.max(min_y)..=start.max(top + 1)).rev() {
            let Some(state) = column.get_mut((y - min_y) as usize) else {
                continue;
            };
            if (*state == self.id(BaseBlock::Air) && y < top && random.next_double() > 0.01)
                || (*state == self.id(BaseBlock::Water)
                    && y > bottom
                    && y < sea_level
                    && random.next_double() > 0.15)
            {
                *state = if depth <= max_snow && y > snow_height {
                    depth += 1;
                    self.snow
                } else {
                    self.ice
                };
            }
        }
    }
}
