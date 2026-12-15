//! Shared geometry of vanilla standing trees. The world supplies material
//! rules and records writes. Decorators and leaf distances run afterwards.
pub(crate) mod azalea;
mod cherry;
pub(crate) mod dark_oak;
pub(crate) mod giant;
pub(crate) mod jungle;
pub(crate) mod mangrove;
pub(crate) mod poplar;

use crate::random::RandomSource;
use std::collections::HashSet;

pub(crate) type Pos = [i32; 3];

// Direction.Plane.HORIZONTAL orders the four faces clockwise from north.
const HORIZONTAL: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

/// RandomSpreadFoliagePlacer. Draw the block provider only after a
/// successful site check so later offset draws remain aligned.
pub(crate) fn spread_leaves<R: RandomSource>(
    random: &mut R,
    attachments: Vec<Pos>,
    attempts: i32,
    mut place: impl FnMut(Pos, &mut R) -> bool,
) -> Vec<Pos> {
    let mut foliage = Vec::new();
    for attachment in attachments {
        for _ in 0..attempts {
            let mut p = attachment;
            for (n, bound) in p.iter_mut().zip([3, 2, 3]) {
                *n += random.next_bounded(bound) - random.next_bounded(bound);
            }
            if place(p, random) {
                foliage.push(p);
            }
        }
    }
    foliage
}

// FoliageAttachment position and horizontal radius offset.
type Attachment = (Pos, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Foliage {
    Blob,
    Fancy,
    Acacia,
    Cherry,
    Spruce,
    Pine,
}

pub(crate) trait TreeWorld {
    fn min_y(&self) -> i32;
    /// Exclusive upper build limit.
    fn max_y(&self) -> i32;
    /// Trunk clearance accepts logs as well as replaceable states.
    fn clear(&self, pos: Pos) -> bool;
    fn replaceable(&self, pos: Pos) -> bool;
    /// Return true if the soil provider placed a state below the trunk.
    fn soil(&mut self, pos: Pos) -> bool;
    /// Axes are X, Y, Z in that order.
    fn log(&mut self, pos: Pos, axis: usize);
    /// Place a replaceable, non-persistent leaf with the local water state.
    fn leaf(&mut self, pos: Pos) -> bool;
}

/// Preserve the placement order and the RNG state seen by decorators. The
/// trunk list includes soil writes. Overlapping crowns may repeat a leaf.
pub(crate) fn grow(
    world: &mut impl TreeWorld,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
    [base, a, b]: [i32; 3],
    foliage: Foliage,
) -> Option<(Vec<Pos>, Vec<Pos>)> {
    let height = base + random.next_bounded(a + 1) + random.next_bounded(b + 1);
    // Radius and layer counts are sampled even if the clearance test fails.
    let (layers, radius) = match foliage {
        Foliage::Blob => (3, 2),
        Foliage::Fancy => (4, 2),
        Foliage::Acacia => (0, 2),
        Foliage::Cherry => (5, 4),
        Foliage::Pine => {
            let h = 3 + random.next_bounded(2);
            (h, 1 + random.next_bounded((height - h + 1).max(1)))
        }
        Foliage::Spruce => (
            (height - 1 - random.next_bounded(2)).max(4),
            2 + random.next_bounded(2),
        ),
    };
    if y <= world.min_y() || y + height + 1 > world.max_y() {
        return None;
    }
    let (limit, upper) = match foliage {
        Foliage::Blob => (1, 1),
        Foliage::Fancy => (0, 0),
        Foliage::Acacia | Foliage::Cherry => (1, 2),
        Foliage::Pine | Foliage::Spruce => (2, 2),
    };
    let mut clipped = height;
    'scan: for dy in 0..=height + 1 {
        let r = if dy < limit { 0 } else { upper };
        for dx in -r..=r {
            for dz in -r..=r {
                if !world.clear([x + dx, y + dy, z + dz]) {
                    clipped = dy - 2;
                    break 'scan;
                }
            }
        }
    }
    if clipped < height && !(matches!(foliage, Foliage::Fancy) && clipped >= 4) {
        return None;
    }
    let mut trunks = vec![];
    let soil = [x, y - 1, z];
    if world.soil(soil) {
        trunks.push(soil);
    }
    let centers = match foliage {
        Foliage::Fancy => fancy(world, random, [x, y, z], clipped, &mut trunks),
        Foliage::Acacia => forking(world, random, [x, y, z], clipped, &mut trunks),
        Foliage::Cherry => cherry::trunk(world, random, [x, y, z], clipped, &mut trunks),
        _ => {
            for dy in 0..clipped {
                let pos = [x, y + dy, z];
                if world.replaceable(pos) {
                    world.log(pos, 1);
                    trunks.push(pos);
                }
            }
            vec![([x, y + clipped, z], 0)]
        }
    };
    let mut leaves = vec![];
    for ([cx, cy, cz], radius_offset) in centers {
        let rows = foliage.rows(layers, radius, radius_offset, random);
        for (dy, r) in rows {
            for dx in -r..=r {
                for dz in -r..=r {
                    if foliage.skip(dx.abs(), dz.abs(), dy, r, random) {
                        continue;
                    }
                    let p = [cx + dx, cy + dy, cz + dz];
                    if world.leaf(p) {
                        leaves.push(p);
                    }
                }
            }
            if foliage == Foliage::Cherry && dy < 0 {
                cherry::hang(world, random, [cx, cy, cz], dy, r, &mut leaves);
            }
        }
    }
    if trunks.is_empty() && leaves.is_empty() {
        return None;
    }
    Some((trunks, leaves))
}

impl Foliage {
    fn rows(
        self,
        layers: i32,
        radius: i32,
        radius_offset: i32,
        random: &mut impl RandomSource,
    ) -> Vec<(i32, i32)> {
        let mut rows = Vec::with_capacity((layers + 3) as usize);
        match self {
            Self::Blob => {
                for dy in (-layers..=0).rev() {
                    rows.push((dy, (radius - 1 - dy / 2).max(0)));
                }
            }
            Self::Fancy => {
                for dy in (0..=layers).rev() {
                    rows.push((dy, radius + i32::from(dy != 0 && dy != layers)));
                }
            }
            Self::Acacia => {
                // AcaciaFoliagePlacer visits the upper row twice, starting
                // with its small central square before adding the arms.
                rows.push((-1, radius + radius_offset));
                rows.push((0, radius - 1));
                rows.push((0, radius + radius_offset - 1));
            }
            Self::Cherry => {
                let r = radius + radius_offset - 1;
                rows.push((layers - 3, r - 2));
                rows.push((layers - 4, r - 1));
                rows.extend((0..=layers - 5).rev().map(|dy| (dy, r)));
                rows.extend([(-1, r), (-2, r - 1)]);
            }
            Self::Pine => {
                let mut r = 0;
                for dy in (1 - layers..=1).rev() {
                    rows.push((dy, r));
                    if r >= 1 && dy == 2 - layers {
                        r -= 1;
                    } else if r < radius {
                        r += 1;
                    }
                }
            }
            Self::Spruce => {
                let offset = random.next_bounded(3);
                let mut r = random.next_bounded(2);
                let (mut min, mut max) = (0, 1);
                for dy in (-layers..=offset).rev() {
                    rows.push((dy, r));
                    if r >= max {
                        r = min;
                        min = 1;
                        max = (max + 1).min(radius);
                    } else {
                        r += 1;
                    }
                }
            }
        }
        rows
    }
    fn skip(self, x: i32, z: i32, y: i32, r: i32, random: &mut impl RandomSource) -> bool {
        match self {
            Self::Blob => x == r && z == r && (random.next_bounded(2) == 0 || y == 0),
            Self::Fancy => (2 * x + 1).pow(2) + (2 * z + 1).pow(2) > 4 * r * r,
            Self::Cherry => cherry::skip(x, z, y, r, random),
            Self::Acacia if y == 0 => (x > 1 || z > 1) && x != 0 && z != 0,
            Self::Acacia | Self::Spruce | Self::Pine => x == r && z == r && r > 0,
        }
    }
}

/// ForkingTrunkPlacer. Both sloping limbs use vertical logs. The crown
/// follows the final horizontal offset and the highest log actually placed.
fn forking(
    world: &mut impl TreeWorld,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
    height: i32,
    trunks: &mut Vec<Pos>,
) -> Vec<Attachment> {
    use std::ops::Range;

    let mut centers = Vec::with_capacity(2);
    let mut limb = |[dx, dz]: [i32; 2], rows: Range<i32>, lean: Range<i32>, offset| {
        let (mut tx, mut tz) = (x, z);
        let mut top = None;
        for dy in rows {
            if lean.contains(&dy) {
                tx += dx;
                tz += dz;
            }
            let pos = [tx, y + dy, tz];
            if world.replaceable(pos) {
                world.log(pos, 1);
                trunks.push(pos);
                top = Some(y + dy + 1);
            }
        }
        if let Some(ty) = top {
            centers.push(([tx, ty, tz], offset));
        }
    };

    let lean = HORIZONTAL[random.next_bounded(4) as usize];
    let start = height - random.next_bounded(4) - 1;
    let steps = 3 - random.next_bounded(3);
    limb(lean, 0..height, start..start + steps, 1);

    let branch = HORIZONTAL[random.next_bounded(4) as usize];
    if branch != lean {
        let first = start - random.next_bounded(2) - 1;
        let length = 1 + random.next_bounded(3);
        // Rows below one consume steps without moving the branch.
        let rows = first.max(1)..(first + length).min(height);
        limb(branch, rows.clone(), rows, 0);
    }
    centers
}

/// Fancy oak branches. Limb interpolation is deliberately f32, while
/// horizontal cluster positions and branch slopes use f64.
fn fancy(
    world: &mut impl TreeWorld,
    random: &mut impl RandomSource,
    [x, y, z]: Pos,
    height: i32,
    trunks: &mut Vec<Pos>,
) -> Vec<Attachment> {
    let height = height + 2;
    let top = y + (f64::from(height) * 0.618).floor() as i32;
    let mut branches = vec![([x, top, z], [x, y + height - 5, z])];
    for rel in (0..=height - 5).rev() {
        if (rel as f32) < height as f32 * 0.3 {
            continue;
        }
        let half = height as f32 * 0.5;
        let dy = half - rel as f32;
        let shape = (half * half - dy * dy).sqrt() * 0.5;
        let radius = f64::from(shape) * (f64::from(random.next_float()) + 0.328);
        let angle = f64::from(random.next_float() * 2.) * std::f64::consts::PI;
        let dx = (radius * angle.sin() + 0.5).floor() as i32;
        let dz = (radius * angle.cos() + 0.5).floor() as i32;
        let end = [x + dx, y + rel - 1, z + dz];
        if !branch_clear(world, end, [end[0], end[1] + 5, end[2]]) {
            continue;
        }
        let base_y = f64::from(end[1]) - f64::from(dx * dx + dz * dz).sqrt() * 0.381;
        let base = [
            x,
            if base_y > f64::from(top) {
                top
            } else {
                base_y as i32
            },
            z,
        ];
        if branch_clear(world, base, end) {
            branches.push((base, end));
        }
    }
    let mut place = |start: Pos, end: Pos| {
        for p in limb(start, end) {
            if world.replaceable(p) {
                let dx = (p[0] - start[0]).abs();
                let dz = (p[2] - start[2]).abs();
                let axis = if dx == 0 && dz == 0 {
                    1
                } else if dx >= dz {
                    0
                } else {
                    2
                };
                world.log(p, axis);
                trunks.push(p);
            }
        }
    };
    place([x, y, z], [x, top, z]);
    let mut centers = vec![];
    for (base, end) in branches {
        if f64::from(base[1] - y) >= f64::from(height) * 0.2 {
            if base != end {
                place(base, end);
            }
            centers.push((end, 0));
        }
    }
    centers
}

fn branch_clear(world: &impl TreeWorld, start: Pos, end: Pos) -> bool {
    start == end || limb(start, end).all(|p| world.clear(p))
}

fn limb(start: Pos, end: Pos) -> impl Iterator<Item = Pos> {
    let delta: Pos = std::array::from_fn(|i| end[i] - start[i]);
    let steps = delta.into_iter().map(i32::abs).max().unwrap();
    let increment = delta.map(|d| d as f32 / steps as f32);
    (0..=steps).map(move |n| {
        std::array::from_fn(|i| start[i] + (0.5 + n as f32 * increment[i]).floor() as i32)
    })
}

const DIRECTIONS: [Pos; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

pub(crate) trait LeafWorld {
    /// Logs that prevent decay return zero. Leaves return their current
    /// distance. No other states participate in the search.
    fn distance(&self, pos: Pos) -> Option<u8>;
    fn set_distance(&mut self, pos: Pos, value: u8);
}

pub(crate) fn distances(
    world: &mut impl LeafWorld,
    trunks: &[Pos],
    leaves: &[Pos],
    decorations: HashSet<Pos>,
) -> (Pos, Pos, HashSet<Pos>) {
    let mut low = [i32::MAX; 3];
    let mut high = [i32::MIN; 3];
    for p in leaves.iter().chain(trunks).chain(decorations.iter()) {
        for axis in 0..3 {
            low[axis] = low[axis].min(p[axis]);
            high[axis] = high[axis].max(p[axis]);
        }
    }
    // Neighborhood distances are restricted to the generated tree's
    // bounding box, including any nearby leaves or trunks in that box.
    let mut visited = decorations;
    let mut layers: [Pending; 7] = std::array::from_fn(|_| Pending::new());
    for &trunk in trunks {
        layers[0].insert(trunk);
    }
    let mut distance = 0;
    while distance < 7 {
        let Some(pos) = layers[distance].take_first() else {
            distance += 1;
            continue;
        };
        // A leaf can already be pending in another layer. Java checks
        // visitation on enqueue only. A later pop still writes its value.
        if distance > 0 {
            world.set_distance(pos, distance as u8);
        }
        visited.insert(pos);
        for dir in DIRECTIONS {
            let next: Pos = std::array::from_fn(|i| pos[i] + dir[i]);
            if (0..3).any(|i| next[i] < low[i] || next[i] > high[i]) || visited.contains(&next) {
                continue;
            }
            if let Some(current) = world.distance(next) {
                let candidate = usize::from(current).min(distance + 1);
                if candidate < 7 {
                    layers[candidate].insert(next);
                    distance = distance.min(candidate);
                }
            }
        }
    }
    (low, high, visited)
}

// Stable Y sort after Java HashSet iteration, retaining insertion order
// within each spread-hash bucket.
pub(crate) fn decorator_order(positions: &mut [Pos]) {
    let capacity = (positions.len() * 4)
        .div_ceil(3)
        .next_power_of_two()
        .max(16);
    positions.sort_by_key(|&p| (p[1], bucket(p, capacity)));
}

pub(crate) fn bucket([x, y, z]: Pos, capacity: usize) -> usize {
    let hash = z
        .wrapping_mul(31)
        .wrapping_add(y)
        .wrapping_mul(31)
        .wrapping_add(x) as u32;
    ((hash ^ (hash >> 16)) as usize) & (capacity - 1)
}

/// The vanilla leaf-distance frontier is seven Java HashSets. A set keeps
/// its enlarged bucket count even while the queue drains.
struct Pending {
    positions: Vec<Pos>,
    capacity: usize,
}

impl Pending {
    fn new() -> Self {
        Self {
            positions: vec![],
            capacity: 16,
        }
    }
    fn insert(&mut self, pos: Pos) {
        if !self.positions.contains(&pos) {
            self.positions.push(pos);
            if self.positions.len() > self.capacity * 3 / 4 {
                self.capacity *= 2;
            }
        }
    }
    fn take_first(&mut self) -> Option<Pos> {
        let index = self
            .positions
            .iter()
            .enumerate()
            .min_by_key(|&(_, p)| bucket(*p, self.capacity))?
            .0;
        Some(self.positions.remove(index))
    }
}
