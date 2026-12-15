//! SpeleothemClusterFeature. Pools alter the floor before either end draws
//! its depth, and overlapping tips share one randomly chosen split.
use super::*;

struct Cluster {
    height: i32,
    wetness: f32,
    density: f32,
    radius: [i32; 2],
}

impl Cluster {
    fn height_at(&self, random: &mut Random, distance: i32, max: i32) -> i32 {
        if random.next_float() > self.density {
            return 0;
        }
        let mean = (f64::from(max) * 0.5 * (1. - f64::from(distance.min(8)) / 8.)) as f32;
        (mean + random.next_gaussian() as f32 * 3.).clamp(0., max as f32) as i32
    }

    fn chance(&self, dx: i32, dz: i32) -> f64 {
        let distance = (self.radius[0] - dx.abs()).min(self.radius[1] - dz.abs());
        if distance >= 3 {
            1.
        } else {
            f64::from(0.1f32 + distance as f32 / 3. * (1. - 0.1f32))
        }
    }
}

impl Speleothem {
    pub(super) fn cluster(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: Pos) {
        let minimum = if self.sulfur { 1 } else { 3 };
        let height = minimum + random.next_bounded(4);
        let wetness = if self.sulfur {
            0.
        } else {
            (0.1 + random.next_gaussian() as f32 * 0.3).clamp(0.1, 0.9)
        };
        let density = 0.3 + random.next_float() * (0.7 - 0.3);
        let rx = random.next_int_inclusive(2, 8);
        let rz = random.next_int_inclusive(2, 8);
        let cluster = Cluster {
            height,
            wetness,
            density,
            radius: [rx, rz],
        };
        for dx in -rx..=rx {
            for dz in -rz..=rz {
                self.column(grid, random, &cluster, [x + dx, y, z + dz], [dx, dz]);
            }
        }
    }

    fn column(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        cluster: &Cluster,
        pos: Pos,
        [dx, dz]: [i32; 2],
    ) {
        if !self.empty(grid, pos) {
            return;
        }
        let ceiling = self.edge(grid, pos, 1, 12);
        let mut floor = self.edge(grid, pos, -1, 12);
        if ceiling.is_none() && floor.is_none() {
            return;
        }
        let at = |y| [pos[0], y, pos[2]];
        if random.next_float() < cluster.wetness
            && let Some(y) = floor
            && self.pool(grid, at(y))
        {
            grid.set(at(y), self.water);
            floor = Some(y - 1);
        }
        let chance = cluster.chance(dx, dz);
        let distance = dx.abs() + dz.abs();
        let mut down = 0;
        if random.next_double() < chance
            && let Some(y) = ceiling
            && grid.state(at(y)).block != self.lava
        {
            self.layer(grid, random, at(y), 1);
            let maximum = floor.map_or(cluster.height, |low| cluster.height.min(y - low));
            down = cluster.height_at(random, distance, maximum);
        }
        let mut up = 0;
        if random.next_double() < chance
            && let Some(y) = floor
            && grid.state(at(y)).block != self.lava
        {
            self.layer(grid, random, at(y), -1);
            up = if ceiling.is_some() {
                (down + random.next_int_inclusive(-1, 1)).max(0)
            } else {
                cluster.height_at(random, distance, cluster.height)
            };
        }
        if let (Some(low), Some(high)) = (floor, ceiling)
            && high - down <= low + up
        {
            let split =
                random.next_int_inclusive((high - down).max(low + 1), (low + up).min(high - 1) + 1);
            down = high - split;
            up = split - 1 - low;
        }
        let merge = random.next_boolean()
            && down > 0
            && up > 0
            && matches!((floor,ceiling),(Some(low),Some(high)) if high-low-1==down+up);
        if let Some(y) = ceiling {
            self.grow(grid, at(y), -1, down, merge);
        }
        if let Some(y) = floor {
            self.grow(grid, at(y), 1, up, merge);
        }
    }

    fn layer(&self, grid: &mut Grid, random: &mut Random, mut pos: Pos, dy: i32) {
        for _ in 0..random.next_int_inclusive(2, 4) {
            if !self.place_base(grid, pos) {
                break;
            }
            pos[1] += dy;
        }
    }

    fn pool(&self, grid: &Grid, pos @ [x, y, z]: Pos) -> bool {
        let block = grid.state(pos).block;
        if [self.water_block, self.base_block, self.tip_block].contains(&block)
            || grid.state([x, y + 1, z]).plant.water
        {
            return false;
        }
        [
            [x, y - 1, z],
            [x, y, z - 1],
            [x + 1, y, z],
            [x, y, z + 1],
            [x - 1, y, z],
        ]
        .into_iter()
        .all(|p| {
            let s = grid.state(p);
            s.plant.water || self.stone.contains(&s.block)
        })
    }
}
