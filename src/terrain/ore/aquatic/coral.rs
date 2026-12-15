//! Warm-ocean coral trees, claws and hollow cuboids. A successful
//! coral block is immediately decorated, affecting later water tests.
use super::*;

pub(super) struct Reef {
    pub(super) water: u32,
    pub(super) blocks: [u32; 5],
    pub(super) coral_blocks: Vec<u32>,
    pub(super) plants: Vec<u32>,
    pub(super) walls: Vec<[u32; 4]>,
    pub(super) pickles: [u32; 4],
}

const DIR: [Pos; 4] = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];
const UP: Pos = [0, 1, 0];

fn offset([x, y, z]: Pos, [dx, dy, dz]: Pos) -> Pos {
    [x + dx, y + dy, z + dz]
}

fn shuffle(directions: &mut [usize], random: &mut Random) {
    for i in (1..directions.len()).rev() {
        directions.swap(i, random.next_bounded(i as i32 + 1) as usize);
    }
}

impl Reef {
    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, pos: Pos) -> bool {
        let index = random.next_bounded(15) as usize;
        let block = self.blocks[index / 3];
        match index % 3 {
            0 => self.tree(grid, random, pos, block),
            1 => self.claw(grid, random, pos, block),
            _ => self.cuboid(grid, random, pos, block),
        }
    }

    fn put(&self, grid: &mut Grid, random: &mut Random, pos: Pos, block: u32) -> bool {
        let existing = grid.state(pos).block;
        let above = offset(pos, UP);
        if (existing != self.water && !self.coral_blocks.contains(&existing))
            || grid.state(above).block != self.water
        {
            return false;
        }
        grid.set(pos, block);
        match random.next_bounded(80) {
            0..20 => grid.set(
                above,
                self.plants[random.next_bounded(self.plants.len() as i32) as usize],
            ),
            20..23 => grid.set(above, self.pickles[random.next_bounded(4) as usize]),
            _ => {}
        }
        for (i, direction) in DIR.into_iter().enumerate() {
            let side = offset(pos, direction);
            if random.next_float() < 0.2 && grid.state(side).block == self.water {
                let state = self.walls[random.next_bounded(self.walls.len() as i32) as usize][i];
                grid.set(side, state);
            }
        }
        true
    }

    fn tree(&self, grid: &mut Grid, random: &mut Random, mut pos: Pos, block: u32) -> bool {
        for _ in 0..random.next_bounded(3) + 1 {
            if !self.put(grid, random, pos, block) {
                return true;
            }
            pos[1] += 1;
        }
        let count = random.next_bounded(3) + 2;
        let mut branches = [0, 1, 2, 3];
        shuffle(&mut branches, random);
        for &i in &branches[..count as usize] {
            let mut p = offset(pos, DIR[i]);
            let mut segment = 0;
            for k in 0..random.next_bounded(5) + 2 {
                if !self.put(grid, random, p, block) {
                    break;
                }
                segment += 1;
                p[1] += 1;
                if k == 0 || (segment >= 2 && random.next_float() < 0.25) {
                    p = offset(p, DIR[i]);
                    segment = 0;
                }
            }
        }
        true
    }

    fn claw(&self, grid: &mut Grid, random: &mut Random, pos: Pos, block: u32) -> bool {
        if !self.put(grid, random, pos, block) {
            return false;
        }
        let main = random.next_bounded(4) as usize;
        let count = random.next_bounded(2) + 2;
        let mut branches = [main, (main + 1) % 4, (main + 3) % 4];
        shuffle(&mut branches, random);
        for &i in &branches[..count as usize] {
            let sideways = random.next_bounded(2) + 1;
            let mut p = offset(pos, DIR[i]);
            let (segment, length) = if main == i {
                (DIR[i], random.next_bounded(3) + 2)
            } else {
                p[1] += 1;
                (
                    [DIR[i], UP][random.next_bounded(2) as usize],
                    random.next_bounded(3) + 3,
                )
            };
            for _ in 0..sideways {
                if !self.put(grid, random, p, block) {
                    break;
                }
                p = offset(p, segment);
            }
            p = offset(p, segment.map(|v| -v));
            p[1] += 1;
            for _ in 0..length {
                p = offset(p, DIR[main]);
                if !self.put(grid, random, p, block) {
                    break;
                }
                if random.next_float() < 0.25 {
                    p[1] += 1;
                }
            }
        }
        true
    }

    fn cuboid(&self, grid: &mut Grid, random: &mut Random, [x, y, z]: Pos, block: u32) -> bool {
        let y = y - 3 + random.next_bounded(3);
        let [height, width, length] = std::array::from_fn(|_| random.next_bounded(3) + 3);
        let mut placed = false;
        for dx in 0..=width {
            for dy in 0..=height {
                for dz in 0..=length {
                    // Only face interiors, excluding edges and the solid core.
                    let faces = i32::from(dx == 0 || dx == width)
                        + i32::from(dy == 0 || dy == height)
                        + i32::from(dz == 0 || dz == length);
                    if faces == 1 && random.next_float() < 0.9 {
                        placed |= self.put(grid, random, [x + dx, y + dy, z + dz], block);
                    }
                }
            }
        }
        placed
    }
}
