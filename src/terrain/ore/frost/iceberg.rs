//! Above-water crown, exposed-face smoothing, submerged body and cut-out.
//! Java evaluates the random radius per candidate, including cells outside
//! the resulting shape. Keep each loop and conditional draw in that order.
use super::*;

// Keep Canvas's narrow random doubles on the existing host path. Stock
// BitRandomSource scales all 53 bits before computing the ellipse angle.
#[derive(Clone, Copy)]
enum Arithmetic {
    Host,
    Vanilla,
}

impl Arithmetic {
    fn double(self, random: &mut Random) -> f64 {
        match self {
            Self::Host => random.next_double(),
            Self::Vanilla => {
                // Draw from the current counted stream without cloning or reseeding.
                let high = u64::from(random.next_bits(26));
                let low = u64::from(random.next_bits(27));
                ((high << 27) | low) as f64 / 9_007_199_254_740_992.0
            }
        }
    }

    fn rotation(self, angle: f64) -> (f64, f64) {
        match self {
            Self::Host => (angle.cos(), angle.sin()),
            Self::Vanilla => crabgen_engine::iceberg_rotation(angle),
        }
    }
}

struct Berg<'a> {
    ice: &'a Ice,
    state: u32,
    origin: Pos,
    snow: bool,
    arithmetic: Arithmetic,
    angle: f64,
    rotation: (f64, f64),
    axes: [i32; 2],
    ellipse: bool,
    width: i32,
    height: i32,
}

impl Ice {
    pub(super) fn iceberg(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, _, z]: Pos,
        state: u32,
    ) -> bool {
        let arithmetic = if grid.generation_floors.is_empty() {
            Arithmetic::Host
        } else {
            Arithmetic::Vanilla
        };
        let snow = arithmetic.double(random) > 0.7;
        let angle = arithmetic.double(random) * std::f64::consts::TAU;
        let axes = [11 - random.next_bounded(5), 3 + random.next_bounded(3)];
        let ellipse = arithmetic.double(random) > 0.7;
        let mut height = if ellipse {
            random.next_bounded(6) + 6
        } else {
            random.next_bounded(15) + 3
        };
        if !ellipse && arithmetic.double(random) > 0.9 {
            height += random.next_bounded(19) + 7;
        }
        let depth = (height + random.next_bounded(11)).min(18);
        let width = (height + random.next_bounded(7) - random.next_bounded(5)).min(11);
        let a = if ellipse { axes[0] } else { 11 };
        let berg = Berg {
            ice: self,
            state,
            origin: [x, grid.sea_level, z],
            snow,
            arithmetic,
            angle,
            rotation: arithmetic.rotation(angle),
            axes,
            ellipse,
            width,
            height,
        };
        for dx in -a..a {
            for dz in -a..a {
                for dy in 0..height {
                    // On the ellipse path the radius isn't used and consumes no draws.
                    let radius = if ellipse {
                        0
                    } else {
                        round(random, dy, height, width)
                    };
                    if ellipse || dx < radius {
                        berg.block(grid, random, [dx, dy, dz], height, radius, a);
                    }
                }
            }
        }
        berg.smooth(grid);
        for dx in -a..a {
            for dz in -a..a {
                for offset in 1..depth {
                    let taper = if ellipse {
                        (a as f32 * (1. - (offset * offset) as f32 / (depth as f32 * 8.))).ceil()
                            as i32
                    } else {
                        a
                    };
                    let radius = steep(random, offset, depth, width);
                    if dx < radius {
                        berg.block(grid, random, [dx, -offset, dz], depth, radius, taper);
                    }
                }
            }
        }
        if arithmetic.double(random) > if ellipse { 0.1 } else { 0.7 } {
            berg.cut_out(grid, random);
        }
        true
    }

    fn iceberg_block(&self, block: u32) -> bool {
        block == self.packed || block == self.snow || block == self.blue
    }
}

impl Berg<'_> {
    fn pos(&self, dx: i32, dy: i32, dz: i32) -> Pos {
        [
            self.origin[0] + dx,
            self.origin[1] + dy,
            self.origin[2] + dz,
        ]
    }

    fn block(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [dx, dy, dz]: Pos,
        height: i32,
        radius: i32,
        a: i32,
    ) {
        let distance = if self.ellipse {
            let mut c = self.axes[1];
            if dy > 0 && height - dy <= 3 {
                c -= 4 - (height - dy);
            }
            ellipse(dx, dz, a, c, self.rotation)
        } else {
            // Zero radius yields positive infinity, matching Java.
            let off = 10. * random.next_float().clamp(0.2, 0.8) / radius as f32;
            f64::from(off) + f64::from(dx * dx) + f64::from(dz * dz) - f64::from(radius * radius)
        };
        if distance >= 0. || distance.is_nan() {
            return;
        }
        let threshold = if self.ellipse {
            -0.5
        } else {
            f64::from(-6 - random.next_bounded(3))
        };
        if distance > threshold && self.arithmetic.double(random) > 0.9 {
            return;
        }
        let pos = self.pos(dx, dy, dz);
        let current = grid.state(pos);
        if current.air || [self.ice.snow, self.ice.ice, self.ice.water].contains(&current.block) {
            let can_snow = !self.ellipse || self.arithmetic.double(random) > 0.05;
            let divisor = if self.ellipse { 3 } else { 2 };
            let capped = self.snow
                && current.block != self.ice.water
                && f64::from(height - dy)
                    <= f64::from(random.next_bounded((height / divisor).max(1)))
                        + f64::from(height) * 0.6
                && can_snow;
            grid.set(
                pos,
                if capped {
                    self.ice.snow_state
                } else {
                    self.state
                },
            );
        }
    }

    fn smooth(&self, grid: &mut Grid) {
        let a = if self.ellipse {
            self.axes[0]
        } else {
            self.width / 2
        };
        for dx in -a..=a {
            for dz in -a..=a {
                for dy in 0..=self.height {
                    let pos = self.pos(dx, dy, dz);
                    let block = grid.state(pos).block;
                    let solid = self.ice.iceberg_block(block);
                    if !solid && block != self.ice.layer {
                        continue;
                    }
                    if grid.air(self.pos(dx, dy - 1, dz)) {
                        grid.set(pos, 0);
                        grid.set(self.pos(dx, dy + 1, dz), 0);
                    } else if solid
                        && SIDES[2..]
                            .iter()
                            .filter(|&&[ox, _, oz]| {
                                !self
                                    .ice
                                    .iceberg_block(grid.state(self.pos(dx + ox, dy, dz + oz)).block)
                            })
                            .count()
                            >= 3
                    {
                        grid.set(pos, 0);
                    }
                }
            }
        }
    }

    fn cut_out(&self, grid: &mut Grid, random: &mut Random) {
        let mut sign = || if random.next_boolean() { -1 } else { 1 };
        let signs = [sign(), sign()];
        let w = self.width;
        let mut offset = || {
            let r = random.next_bounded((w / 2 - 2).max(1));
            if random.next_boolean() {
                w / 2 + 1 - random.next_bounded((w - w / 2 - 1).max(1))
            } else {
                r
            }
        };
        let mut delta = [offset(), offset()];
        if self.ellipse {
            delta.fill(random.next_bounded((self.axes[0] - 5).max(1)));
        }
        let center = [delta[0] * signs[0], delta[1] * signs[1]];
        let angle = if self.ellipse {
            self.angle + std::f64::consts::FRAC_PI_2
        } else {
            self.arithmetic.double(random) * std::f64::consts::TAU
        };
        let rotation = self.arithmetic.rotation(angle);
        for dy in 0..self.height - 3 {
            let radius = round(random, dy, self.height, w);
            self.carve(grid, center, rotation, radius, dy);
        }
        let mut dy = -1;
        // The loop limit itself samples once per iteration, including exit.
        while dy > -self.height + random.next_bounded(5) {
            let radius = steep(random, -dy, self.height, w);
            self.carve(grid, center, rotation, radius, dy);
            dy -= 1;
        }
    }

    fn carve(
        &self,
        grid: &mut Grid,
        [cx, cz]: [i32; 2],
        rotation: (f64, f64),
        radius: i32,
        dy: i32,
    ) {
        let a = radius + 1 + self.axes[0] / 3;
        let c = (radius - 3).min(3) + self.axes[1] / 2 - 1;
        for dx in -a..a {
            for dz in -a..a {
                let pos = self.pos(dx, dy, dz);
                if ellipse(dx - cx, dz - cz, a, c, rotation) < 0.
                    && self.ice.iceberg_block(grid.state(pos).block)
                {
                    if dy < 0 {
                        grid.set(pos, self.ice.water_state);
                    } else {
                        grid.set(pos, 0);
                        let above = self.pos(dx, dy + 1, dz);
                        if grid.state(above).block == self.ice.layer {
                            grid.set(above, 0);
                        }
                    }
                }
            }
        }
    }
}

fn ellipse(dx: i32, dz: i32, a: i32, c: i32, (cos, sin): (f64, f64)) -> f64 {
    let (x, z) = (f64::from(dx), f64::from(dz));
    let u = (x * cos - z * sin) / f64::from(a);
    let v = (x * sin + z * cos) / f64::from(c);
    u * u + v * v - 1.
}

fn round(random: &mut Random, y: i32, height: i32, width: i32) -> i32 {
    let k = 3.5 - random.next_float();
    let scale = if height > 15 + random.next_bounded(5) {
        let dy = if y < 3 + random.next_bounded(6) {
            y / 2
        } else {
            y
        };
        1. - dy as f32 / (height as f32 * k * 0.4)
    } else {
        1. - (y * y) as f32 / (height as f32 * k)
    };
    (scale * width as f32 / 2.).ceil() as i32
}

fn steep(random: &mut Random, y: i32, height: i32, width: i32) -> i32 {
    let k = 1. + random.next_float() / 2.;
    let scale = 1. - y as f32 / (height as f32 * k);
    (scale * width as f32 / 2.).ceil() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::ore::tests::{decorator, volume};

    #[test]
    fn stock_angle_keeps_all_bits_and_preserves_the_next_draw() {
        let mut stream = Random::new(XoroshiroRandomSource::new(0));
        let seed = stream.set_decoration_seed(12345, 1030 * 16, 1022 * 16);
        stream.set_feature_seed(seed, 0, 2);
        assert!(stream.next_float() < 1.0 / 16.0);
        assert_eq!((stream.next_bounded(16), stream.next_bounded(16)), (3, 14));
        let mut old = stream.clone();
        let stock = Arithmetic::Vanilla;
        assert_eq!(stock.double(&mut stream).to_bits(), 0x3fca_a113_bd30_4370);
        let angle = stock.double(&mut stream) * std::f64::consts::TAU;
        assert_eq!(angle.to_bits(), 0x3fe2_4f31_8d89_1e1c);
        let rotation = stock.rotation(angle);
        assert_eq!(ellipse(-4, 0, 4, 4, rotation).to_bits(), 0);
        assert_eq!(
            Arithmetic::Host.double(&mut old).to_bits(),
            0x3fca_a113_c000_0000
        );
        assert_eq!(
            Arithmetic::Host.double(&mut old).to_bits(),
            0x3fb7_4feb_a000_0000
        );
        assert_eq!(old.state(), stream.state());
    }

    #[test]
    fn packed_iceberg_matches_the_stock_26_3_open_water_pilot() {
        // All touched columns in this seed's pilot have water up to 62 and
        // air above. The near-boundary decision changes the eventual cut.
        let mut sample = decorator();
        sample.seed = 12345;
        sample.crabgen_zoom = crabgen_engine::BiomeZoom::java_26_3(sample.seed);
        sample.zoom = BiomeZoom::new(sample.seed);
        sample.min_y = 48;
        sample.height = 32;
        sample.noise_height = 32;
        let placed = &mut sample.features[0];
        placed.step = 2;
        placed.index = 0;
        placed.count = Count::Rare(16);
        placed.placement = Placement::InSquare;
        placed.kind = Feature::Frost(Frost::Iceberg {
            ice: Ice {
                water: 1,
                packed: 2,
                layer: 3,
                ice: 4,
                snow: 5,
                blue: 6,
                water_state: 1,
                packed_state: 2,
                snow_state: 5,
                blue_state: 6,
            },
            material: 2,
        });
        let mut water = volume();
        water.cells.states = vec![0; 256 * 32];
        water.cells.updates = vec![false; 256 * 32];
        water.biomes = vec![[0; 64]; 2];
        for column in water.cells.states.chunks_exact_mut(32) {
            column[..15].fill(1);
        }
        let mut volumes = vec![water; 9];
        let mut chunks = volumes
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        let floors = vec![Arc::new(crate::terrain::GenerationHeights::flat(48)); 9];
        let report = sample
            .run_grid_with_floors(1029, 1021, 3, &mut chunks, None, &floors)
            .unwrap();
        let packed = volumes
            .iter()
            .flat_map(|v| &v.cells.states)
            .filter(|&&s| s == 2)
            .count();
        assert_eq!(report.stats.random_draws, 4 + 5992);
        assert_eq!(packed, 674);
    }
}
