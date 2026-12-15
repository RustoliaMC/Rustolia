//! Block geometry, light coordinates and numerical helpers.

pub type BlockPos = [i32; 3];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub fn offset(self, mut pos: BlockPos, amount: i32) -> BlockPos {
        let coordinate = &mut pos[self as usize];
        *coordinate = coordinate.wrapping_add(amount);
        pos
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FoundRectangle {
    pub min_corner: BlockPos,
    pub axis1_size: usize,
    pub axis2_size: usize,
}

pub fn max_histogram_rectangle(columns: &[usize]) -> (std::ops::Range<usize>, usize) {
    let mut stack: Vec<usize> = Vec::new();
    let mut best = (0..0, 0);
    for (column, height) in columns.iter().copied().chain([0]).enumerate() {
        while let Some(&top) = stack.last() {
            let stack_height = columns[top];
            if height >= stack_height {
                break;
            }
            stack.pop();
            let start = stack.last().map_or(0, |&index| index + 1);
            if (stack_height as u128) * ((column - start) as u128)
                > (best.1 as u128) * (best.0.len() as u128)
            {
                best = (start..column, stack_height);
            }
        }
        stack.push(column);
    }
    best
}

pub fn get_largest_rectangle_around(
    center: BlockPos,
    axis1: Axis,
    limit1: i32,
    axis2: Axis,
    limit2: i32,
    mut test: impl FnMut(BlockPos) -> bool,
) -> FoundRectangle {
    let mut run = |start, axis: Axis, direction, limit| {
        (1..=limit)
            .take_while(|&step| test(axis.offset(start, direction * step)))
            .count() as i32
    };
    let left = run(center, axis1, -1, limit1);
    let right = run(center, axis1, 1, limit1);
    let down = run(center, axis2, -1, limit2);
    let up = run(center, axis2, 1, limit2);
    let mut bounds = Vec::new();
    for (direction, length) in [(-1, left), (1, right)] {
        let (mut below, mut above) = (down, up);
        if direction == 1 {
            bounds.push((down, up));
        }
        for distance in 1..=length {
            let position = axis1.offset(center, distance * direction);
            below = run(position, axis2, -1, below);
            above = run(position, axis2, 1, above);
            bounds.push((below, above));
        }
        if direction == -1 {
            bounds.reverse();
        }
    }
    let mut columns = vec![0; bounds.len()];
    let mut best = FoundRectangle {
        min_corner: center,
        axis1_size: 0,
        axis2_size: 0,
    };
    for bottom in (0..=down).rev() {
        for (height, &(below, above)) in columns.iter_mut().zip(&bounds) {
            *height = if bottom >= down - below {
                (i64::from(down) + i64::from(above) + 1 - i64::from(bottom)) as usize
            } else {
                0
            };
        }
        let (range, height) = max_histogram_rectangle(&columns);
        if range.len() as u128 * height as u128 > best.axis1_size as u128 * best.axis2_size as u128
        {
            best = FoundRectangle {
                min_corner: axis2.offset(
                    axis1.offset(center, (range.start as i64 - i64::from(left)) as i32),
                    bottom - down,
                ),
                axis1_size: range.len(),
                axis2_size: height,
            };
        }
    }
    best
}

pub fn get_top_connected_block<T: Eq>(
    mut pos: BlockPos,
    axis: Axis,
    direction: i32,
    mut state: impl FnMut(BlockPos) -> T,
    body: &T,
    head: &T,
) -> Option<BlockPos> {
    loop {
        pos = axis.offset(pos, direction);
        let block = state(pos);
        if &block != body {
            return (&block == head).then_some(pos);
        }
    }
}

pub const MAX_POSITION_DIFFERENCE_PACKING_RADIUS: i32 = 127;

fn pack_difference(diff: BlockPos, radii: BlockPos) -> u32 {
    diff.into_iter()
        .zip(radii)
        .fold(0, |packed, (diff, radius)| {
            (packed << 8) | (diff.wrapping_add(radius) as u32 & 255)
        })
}

pub fn clamped_pack_difference_in_position(
    pos: BlockPos,
    target: BlockPos,
    radii: BlockPos,
) -> u32 {
    pack_difference(
        std::array::from_fn(|i| target[i].wrapping_sub(pos[i]).clamp(-127, 127)),
        radii.map(|r| r.clamp(0, 127)),
    )
}

pub fn pack_difference_in_position(
    pos: BlockPos,
    target: BlockPos,
    radii: BlockPos,
) -> Option<u32> {
    let diff: BlockPos = std::array::from_fn(|i| target[i].wrapping_sub(pos[i]));
    (radii.iter().all(|&r| r <= 127) && diff.iter().all(|d| (-127..=127).contains(d)))
        .then(|| pack_difference(diff, radii))
}

pub fn unpack_difference_in_position(
    pos: BlockPos,
    packed: u32,
    radii: BlockPos,
) -> Option<BlockPos> {
    radii.iter().all(|&r| r <= 127).then(|| {
        std::array::from_fn(|i| {
            pos[i]
                .wrapping_add(((packed >> (16 - i * 8)) & 255) as i32)
                .wrapping_sub(radii[i])
        })
    })
}

pub const fn lcg_next(seed: i64, salt: i64) -> i64 {
    seed.wrapping_mul(
        seed.wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407),
    )
    .wrapping_add(salt)
}

pub mod light_coords {
    pub const FULL_BRIGHT: i32 = 15728880;
    pub const FULL_SKY: i32 = 15728640;
    pub const fn pack(block: i32, sky: i32) -> i32 {
        block << 4 | sky << 20
    }
    pub const fn block(packed: i32) -> i32 {
        packed >> 4 & 15
    }
    pub const fn sky(packed: i32) -> i32 {
        packed >> 20 & 15
    }
    pub const fn with_block(coords: i32, block: i32) -> i32 {
        coords & 0xff0000 | block << 4
    }
    pub const fn smooth_pack(block: i32, sky: i32) -> i32 {
        block & 255 | (sky & 255) << 16
    }
    pub const fn smooth_block(packed: i32) -> i32 {
        packed & 255
    }
    pub const fn smooth_sky(packed: i32) -> i32 {
        packed >> 16 & 255
    }
    pub fn add_smooth_block_emission(coords: i32, emission: f32) -> i32 {
        smooth_pack(
            (smooth_block(coords) + (emission.clamp(0.0, 1.0) * 240.0) as i32).min(240),
            smooth_sky(coords),
        )
    }
    pub fn max(a: i32, b: i32) -> i32 {
        pack(block(a).max(block(b)), sky(a).max(sky(b)))
    }
    pub fn light_coords_with_emission(coords: i32, emission: i32) -> i32 {
        if emission == 0 {
            coords
        } else {
            pack(block(coords).max(emission), sky(coords).max(emission))
        }
    }
    pub fn smooth_blend(a: i32, b: i32, c: i32, center: i32) -> i32 {
        let mut sum = center;
        for mut neighbor in [a, b, c] {
            if sky(center) > 2 || block(center) > 2 {
                if neighbor == 0 {
                    neighbor = center;
                } else if sky(neighbor) == 0 {
                    neighbor |= center & 0xff0000;
                }
            }
            sum = sum.wrapping_add(neighbor);
        }
        sum >> 2 & 0xff00ff
    }
    pub fn smooth_weighted_blend(coords: [i32; 4], weights: [f32; 4]) -> i32 {
        let channel = |extract: fn(i32) -> i32| {
            coords
                .into_iter()
                .zip(weights)
                .map(|(value, weight)| extract(value) as f32 * weight)
                .reduce(|a, b| a + b)
                .unwrap_or(0.0) as i32
        };
        smooth_pack(channel(smooth_block), channel(smooth_sky))
    }
    pub fn get_light_coords(
        emissive_rendering: bool,
        emission: i32,
        brightness: impl FnOnce() -> i32,
    ) -> i32 {
        if emissive_rendering {
            return FULL_BRIGHT;
        }
        let coords = brightness();
        if block(coords) < emission {
            with_block(coords, emission)
        } else {
            coords
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Brightness {
    pub block: i32,
    pub sky: i32,
}

impl Brightness {
    pub const FULL_BRIGHT: Self = Self { block: 15, sky: 15 };
    pub const fn pack(self) -> i32 {
        light_coords::pack(self.block, self.sky)
    }
    pub const fn unpack(packed: i32) -> Self {
        Self {
            block: light_coords::block(packed),
            sky: light_coords::sky(packed),
        }
    }
    pub fn checked(block: i32, sky: i32) -> Option<Self> {
        ((0..=15).contains(&block) && (0..=15).contains(&sky)).then_some(Self { block, sky })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SegmentedAnglePrecision {
    bits: u32,
    mask: i32,
    encode: f32,
    decode: f32,
}

impl SegmentedAnglePrecision {
    pub fn new(bits: u32) -> Option<Self> {
        (2..=30).contains(&bits).then(|| {
            let segments = 1 << bits;
            Self {
                bits,
                mask: segments - 1,
                encode: segments as f32 / 360.0,
                decode: 360.0 / segments as f32,
            }
        })
    }
    pub fn mask(self) -> i32 {
        self.mask
    }
    pub fn normalize(self, angle: i32) -> i32 {
        angle & self.mask
    }
    pub fn is_same_axis(self, a: i32, b: i32) -> bool {
        (a ^ b) & (self.mask >> 1) == 0
    }
    /// Horizontal directions use the order south, west, north, east.
    pub fn from_direction(self, horizontal_index: Option<u8>) -> i32 {
        i32::from(horizontal_index.unwrap_or(0) & 3) << (self.bits - 2)
    }
    pub fn from_degrees_with_turns(self, degrees: f32) -> i32 {
        (f64::from(degrees * self.encode) + 0.5).floor() as i32
    }
    pub fn from_degrees(self, degrees: f32) -> i32 {
        self.normalize(self.from_degrees_with_turns(degrees))
    }
    pub fn to_degrees_with_turns(self, angle: i32) -> f32 {
        angle as f32 * self.decode
    }
    pub fn to_degrees(self, angle: i32) -> f32 {
        let value = self.to_degrees_with_turns(self.normalize(angle));
        if value >= 180.0 { value - 360.0 } else { value }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SmoothDouble {
    target: f64,
    remaining: f64,
    last: f64,
}

impl SmoothDouble {
    pub fn get_new_delta_value(&mut self, delta: f64, time: f64) -> f64 {
        self.target += delta;
        let mut delta = self.target - self.remaining;
        let next = self.last + 0.5 * (delta - self.last);
        let sign = delta.signum();
        if sign * delta > sign * self.last {
            delta = next;
        }
        self.last = next;
        let applied = delta * time;
        self.remaining += applied;
        applied
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
