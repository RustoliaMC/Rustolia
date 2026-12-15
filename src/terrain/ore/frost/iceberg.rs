//! Above-water crown, exposed-face smoothing, submerged body and cut-out.
//! Java evaluates the random radius per candidate, including cells outside
//! the resulting shape. Keep each loop and conditional draw in that order.
use super::*;

struct Berg<'a> {
    ice: &'a Ice,
    state: u32,
    origin: Pos,
    snow: bool,
    angle: f64,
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
        let snow = random.next_double() > 0.7;
        let angle = random.next_double() * std::f64::consts::TAU;
        let axes = [11 - random.next_bounded(5), 3 + random.next_bounded(3)];
        let ellipse = random.next_double() > 0.7;
        let mut height = if ellipse {
            random.next_bounded(6) + 6
        } else {
            random.next_bounded(15) + 3
        };
        if !ellipse && random.next_double() > 0.9 {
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
            angle,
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
        if random.next_double() > if ellipse { 0.1 } else { 0.7 } {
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
            ellipse(dx, dz, a, c, self.angle)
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
        if distance > threshold && random.next_double() > 0.9 {
            return;
        }
        let pos = self.pos(dx, dy, dz);
        let current = grid.state(pos);
        if current.air || [self.ice.snow, self.ice.ice, self.ice.water].contains(&current.block) {
            let can_snow = !self.ellipse || random.next_double() > 0.05;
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
            random.next_double() * std::f64::consts::TAU
        };
        for dy in 0..self.height - 3 {
            let radius = round(random, dy, self.height, w);
            self.carve(grid, center, angle, radius, dy);
        }
        let mut dy = -1;
        // The loop limit itself samples once per iteration, including exit.
        while dy > -self.height + random.next_bounded(5) {
            let radius = steep(random, -dy, self.height, w);
            self.carve(grid, center, angle, radius, dy);
            dy -= 1;
        }
    }

    fn carve(&self, grid: &mut Grid, [cx, cz]: [i32; 2], angle: f64, radius: i32, dy: i32) {
        let a = radius + 1 + self.axes[0] / 3;
        let c = (radius - 3).min(3) + self.axes[1] / 2 - 1;
        for dx in -a..a {
            for dz in -a..a {
                let pos = self.pos(dx, dy, dz);
                if ellipse(dx - cx, dz - cz, a, c, angle) < 0.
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

fn ellipse(dx: i32, dz: i32, a: i32, c: i32, angle: f64) -> f64 {
    let (sin, cos) = (angle.sin(), angle.cos());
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
