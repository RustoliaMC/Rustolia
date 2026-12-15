//! Monument room lattice. The local Z axis points north. Remove an
//! opening only when both sides still reach the entrance, then fit
//! larger rooms before the remaining one-cell rooms in shuffled order.
use super::*;

pub(super) const DOWN: usize = 0;
pub(super) const UP: usize = 1;
pub(super) const NORTH: usize = 2;
pub(super) const SOUTH: usize = 3;
pub(super) const WEST: usize = 4;
pub(super) const EAST: usize = 5;

const SOURCE: usize = 2;
const SIZE: usize = 78; // 75 grid slots + roof and two wings
const NONE: usize = SIZE;

#[derive(Clone, Copy)]
pub(super) enum Shape {
    Entry,
    Core,
    XY,
    YZ,
    Z,
    X,
    Y,
    Sponge,
    Simple(i32),
    Wing(i32),
    Penthouse,
}
pub(super) struct Room {
    pub origin: Pos,
    pub width: i32,
    pub depth: i32,
    pub index: usize,
    pub shape: Shape,
}

#[derive(Clone, Copy)]
pub(super) struct Cell {
    next: [usize; 6],
    openings: u8,
    claimed: bool,
}

impl Cell {
    pub(super) fn open(self, direction: usize) -> bool {
        self.openings & (1 << direction) != 0
    }
    pub(super) fn roof(self) -> bool {
        self.next[UP] == NONE
    }
    pub(super) fn count(self) -> u32 {
        self.openings.count_ones()
    }
}

pub(super) struct Layout {
    pub cells: [Cell; SIZE],
    pub pieces: Vec<Room>,
}

impl Layout {
    fn connect(&mut self, i: usize, d: usize, other: usize) {
        self.cells[i].next[d] = other;
        self.cells[other].next[d ^ 1] = i;
        self.cells[i].openings |= 1 << d;
        self.cells[other].openings |= 1 << (d ^ 1);
    }

    fn reaches_entry(&self, i: usize, seen: &mut u128) -> bool {
        if i == SOURCE {
            return true;
        }
        if *seen & (1 << i) != 0 {
            return false;
        }
        *seen |= 1 << i;
        let cell = self.cells[i];
        (0..6).any(|d| cell.open(d) && self.reaches_entry(cell.next[d], seen))
    }

    fn fit(&mut self, i: usize, shape: Shape, dims: [usize; 3]) {
        let [width, height, depth] = dims;
        for y in 0..height {
            for z in 0..depth {
                for x in 0..width {
                    self.cells[i + x + 5 * z + 25 * y].claimed = true;
                }
            }
        }
        self.pieces.push(Room {
            origin: [
                9 + 8 * (i % 5) as i32,
                4 * (i / 25) as i32,
                22 + 8 * (i / 5 % 5) as i32,
            ],
            width: 8 * width as i32,
            depth: 8 * depth as i32,
            index: i,
            shape,
        });
    }

    pub(super) fn new(rng: &mut impl RandomSource) -> Self {
        let mut layout = Self {
            cells: [Cell {
                next: [NONE; 6],
                openings: 0,
                claimed: false,
            }; SIZE],
            pieces: Vec::new(),
        };
        let mut cells = Vec::with_capacity(46);
        for i in 0..75 {
            let (x, y, z) = (i % 5, i / 25, i / 5 % 5);
            if (y < 2 && z < 4) || (y == 2 && z < 2 && (1..=3).contains(&x)) {
                cells.push(i);
                if x > usize::from(y == 2) {
                    layout.connect(i, WEST, i - 1);
                }
                if y > 0 {
                    layout.connect(i, DOWN, i - 25);
                }
                if z > 0 {
                    layout.connect(i, SOUTH, i - 5);
                }
            }
        }
        for (from, d, to) in [(52, UP, 75), (25, SOUTH, 76), (29, SOUTH, 77)] {
            layout.connect(from, d, to);
            layout.cells[to].claimed = true;
        }
        let core = 10 + rng.next_bounded(4) as usize;
        for n in (2..=cells.len()).rev() {
            cells.swap(n - 1, rng.next_bounded(n as i32) as usize);
        }
        for &i in &cells {
            let mut closed = 0;
            for _ in 0..5 {
                let d = rng.next_bounded(6) as usize;
                if !layout.cells[i].open(d) {
                    continue;
                }
                let other = layout.cells[i].next[d];
                layout.cells[i].openings &= !(1 << d);
                layout.cells[other].openings &= !(1 << (d ^ 1));
                if layout.reaches_entry(i, &mut 0) && layout.reaches_entry(other, &mut 0) {
                    closed += 1;
                    if closed == 2 {
                        break;
                    }
                } else {
                    layout.connect(i, d, other);
                }
            }
        }

        use Shape::*;
        layout.fit(SOURCE, Entry, [1, 1, 1]);
        layout.fit(core, Core, [2, 2, 2]);
        for i in cells {
            let cell = layout.cells[i];
            if cell.claimed {
                continue;
            }
            let free = |i: usize, d: usize| {
                let from = layout.cells[i];
                from.open(d) && !layout.cells[from.next[d]].claimed
            };
            let (shape, size) = if free(i, EAST) && free(i, UP) && free(i + 1, UP) {
                (XY, [2, 2, 1])
            } else if free(i, NORTH) && free(i, UP) && free(i + 5, UP) {
                (YZ, [1, 2, 2])
            } else if free(i, NORTH) {
                (Z, [1, 1, 2])
            } else if free(i, EAST) {
                (X, [2, 1, 1])
            } else if free(i, UP) {
                (Y, [1, 2, 1])
            } else if cell.openings & !(1 << DOWN) == 0 {
                (Sponge, [1, 1, 1])
            } else {
                (Simple(rng.next_bounded(3)), [1, 1, 1])
            };
            layout.fit(i, shape, size);
        }
        let design = rng.next_int() & 1;
        for (x, p) in [(1, design), (34, design ^ 1)] {
            layout.pieces.push(Room {
                origin: [x, 1, 1],
                width: 23,
                depth: 21,
                index: 0,
                shape: Wing(p),
            });
        }
        layout.pieces.push(Room {
            origin: [22, 13, 22],
            width: 14,
            depth: 14,
            index: 0,
            shape: Penthouse,
        });
        layout
    }
}
