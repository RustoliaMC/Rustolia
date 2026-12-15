//! Joined rooms share walls and edge openings, but each grid cell
//! keeps its own floor hatch and ceiling test.
use super::piece::{
    Builder,
    Material::{self, *},
};
use super::rooms::*;

impl Builder<'_> {
    pub(super) fn ring(&mut self, block: Material, y: i32, x: i32, z: i32) {
        for u in [0, x] {
            self.fill(block, [u, y, 0, u, y, z]);
        }
        for v in [0, z] {
            self.fill(block, [1, y, v, x - 1, y, v]);
        }
    }

    pub(super) fn core(&mut self) {
        self.fill(Ceiling, [1, 8, 0, 14, 8, 14]);
        self.ring(Brick, 7, 15, 15);
        for y in 1..=6 {
            let block = if matches!(y, 2 | 6) { Gray } else { Brick };
            for x in [0, 15] {
                for (a, b) in [(0, 1), (6, 9), (14, 15)] {
                    self.fill(block, [x, y, a, x, y, b]);
                }
            }
            for (a, b) in [(1, 1), (6, 9), (14, 14)] {
                self.fill(block, [a, y, 0, b, y, 0]);
            }
            self.fill(block, [1, y, 15, 14, y, 15]);
        }
        self.fill(Dark, [6, 3, 6, 9, 6, 9]);
        self.fill(Gold, [7, 4, 7, 8, 5, 8]);
        for x in [6, 9] {
            for z in [6, 9] {
                for y in [3, 6] {
                    self.point(Lamp, x, y, z);
                }
            }
        }
        for x in [5, 10] {
            for z in [6, 9] {
                self.fill(Brick, [x, 1, z, x, 2, z]);
                self.fill(Brick, [z, 1, x, z, 2, x]);
            }
            for z in [5, 10] {
                self.fill(Brick, [x, 2, z, x, 6, z]);
            }
            for z in [1, 9] {
                self.fill(Brick, [x, 7, z, x, 7, z + 5]);
                self.fill(Brick, [z, 7, x, z + 5, 7, x]);
            }
        }
        for (x, dx) in [(2, 1), (13, -1)] {
            for (z, dz) in [(2, 1), (13, -1)] {
                self.point(Brick, x, 1, z);
                self.point(Brick, x, 1, z + dz);
                self.point(Brick, x + dx, 1, z);
            }
        }
    }

    fn paired(&mut self, raised: bool, wide: bool, lower: [Cell; 2], upper: Option<[Cell; 2]>) {
        let top = upper.unwrap_or(lower);
        let ceiling = if upper.is_some() { 8 } else { 4 };
        if raised {
            self.floor(if wide { 8 } else { 0 }, if wide { 0 } else { 8 }, lower[1]);
            self.floor(0, 0, lower[0]);
        }
        for (cell, a, b) in [(top[0], 1, 7), (top[1], 8, 14)] {
            if cell.roof() {
                let [x, z, u, v] = if wide { [a, 1, b, 6] } else { [1, a, 6, b] };
                self.fill(Ceiling, [x, ceiling, z, u, ceiling, v]);
            }
        }
        let (x, z) = if wide { (15, 7) } else { (7, 15) };
        for y in 1..ceiling {
            self.ring(if matches!(y, 2 | 6) { Gray } else { Brick }, y, x, z);
        }
    }

    fn x_openings(&mut self, y: i32, west: Cell, east: Cell) {
        for (cell, x, direction, wall) in [(west, 3, WEST, 0), (east, 11, EAST, 15)] {
            for (d, z) in [(SOUTH, 0), (NORTH, 7)] {
                if cell.open(d) {
                    self.fill(Flood, [x, y, z, x + 1, y + 1, z]);
                }
            }
            if cell.open(direction) {
                self.fill(Flood, [wall, y, 3, wall, y + 1, 4]);
            }
        }
    }

    pub(super) fn double_x(&mut self, raised: bool, west: Cell, east: Cell) {
        self.paired(raised, true, [west, east], None);
        self.fill(Brick, [5, 1, 0, 10, 1, 4]);
        self.fill(Gray, [6, 2, 0, 9, 2, 3]);
        self.fill(Brick, [5, 3, 0, 10, 3, 4]);
        for x in [6, 9] {
            self.point(Lamp, x, 2, 3);
        }
        self.x_openings(1, west, east);
    }

    pub(super) fn double_xy(&mut self, raised: bool, west: Cell, east: Cell, wu: Cell, eu: Cell) {
        self.paired(raised, true, [west, east], Some([wu, eu]));
        self.fill(Brick, [5, 7, 2, 10, 7, 5]);
        for (x, u, a, b) in [(2, 3, 5, 6), (13, 11, 10, 9)] {
            self.fill(Brick, [x, 1, 3, x, 7, 4]);
            self.fill(Brick, [a, 1, 3, a, 3, 4]);
            self.fill(Brick, [a.min(b), 4, 3, a.max(b), 4, 4]);
            for z in [2, 5] {
                self.fill(Brick, [u, 1, z, u + 1, 7, z]);
                self.fill(Brick, [a, 5, z, a, 7, z]);
                self.point(Brick, b, 6, z);
                self.point(Lamp, a, 4, z);
            }
        }
        self.x_openings(1, west, east);
        self.x_openings(5, wu, eu);
    }

    fn z_openings(&mut self, y: i32, south: Cell, north: Cell) {
        for (cell, d, z, off, dirs) in [
            (south, SOUTH, 0, 0, [EAST, WEST]),
            (north, NORTH, 15, 8, [WEST, EAST]),
        ] {
            if cell.open(d) {
                self.fill(Flood, [3, y, z, 4, y + 1, z]);
            }
            for side in dirs {
                if !cell.open(side) {
                    continue;
                }
                let (x, a, c) = if side == EAST { (7, 5, 6) } else { (0, 1, 1) };
                self.fill(Flood, [x, y, off + 3, x, y + 1, off + 4]);
                if y == 5 {
                    self.fill(Brick, [a, 4, off + 2, a + 1, 4, off + 5]);
                    for v in [off + 2, off + 5] {
                        self.fill(Brick, [c, 1, v, c, 3, v]);
                    }
                }
            }
        }
    }

    pub(super) fn double_z(&mut self, raised: bool, south: Cell, north: Cell) {
        self.paired(raised, false, [south, north], None);
        for z in [1, 13] {
            for x in [1, 6] {
                for y in [1, 3] {
                    self.fill(Brick, [x, y, z, x, y, z + 1]);
                }
            }
        }
        for z in [6, 9] {
            self.fill(Brick, [3, 2, z, 4, 2, z]);
            for x in [2, 5] {
                self.fill(Brick, [x, 1, z, x, 3, z]);
            }
        }
        for x in [2, 5] {
            self.fill(Brick, [x, 2, 7, x, 2, 8]);
            for z in [5, 10] {
                self.point(Lamp, x, 2, z);
                self.point(Brick, x, 3, z);
            }
        }
        self.z_openings(1, south, north);
    }

    pub(super) fn double_yz(&mut self, raised: bool, south: Cell, north: Cell, su: Cell, nu: Cell) {
        self.paired(raised, false, [south, north], Some([su, nu]));
        for y in 1..=7 {
            self.fill(
                if matches!(y, 2 | 6) { Lamp } else { Dark },
                [3, y, 7, 4, y, 8],
            );
        }
        self.z_openings(1, south, north);
        self.z_openings(5, su, nu);
    }

    pub(super) fn double_y(&mut self, raised: bool, lower: Cell, upper: Cell) {
        if raised {
            self.floor(0, 0, lower);
        }
        if upper.roof() {
            self.fill(Ceiling, [1, 8, 1, 6, 8, 6]);
        }
        self.ring(Brick, 4, 7, 7);
        for (x, other) in [(2, 1), (5, 6)] {
            for (a, z) in [(1, 2), (5, 5)] {
                self.fill(Brick, [x, 4, a, x, 4, a + 1]);
                self.point(Brick, other, 4, z);
            }
        }
        for (cell, y) in [(lower, 1), (upper, 5)] {
            for (d, z) in [(SOUTH, 0), (NORTH, 7)] {
                if cell.open(d) {
                    for x in [2, 5] {
                        self.fill(Brick, [x, y, z, x, y + 2, z]);
                    }
                    self.fill(Brick, [3, y + 2, z, 4, y + 2, z]);
                } else {
                    self.fill(Brick, [0, y, z, 7, y + 2, z]);
                    self.fill(Gray, [0, y + 1, z, 7, y + 1, z]);
                }
            }
            for (d, x) in [(WEST, 0), (EAST, 7)] {
                if cell.open(d) {
                    for z in [2, 5] {
                        self.fill(Brick, [x, y, z, x, y + 2, z]);
                    }
                    self.fill(Brick, [x, y + 2, 3, x, y + 2, 4]);
                } else {
                    self.fill(Brick, [x, y, 0, x, y + 2, 7]);
                    self.fill(Gray, [x, y + 1, 0, x, y + 1, 7]);
                }
            }
        }
    }
}
