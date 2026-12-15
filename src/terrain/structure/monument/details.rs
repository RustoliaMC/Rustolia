//! Single-cell rooms and the three chambers with elder guardians.
use super::{
    RandomSource,
    piece::{Builder, Material::*},
    rooms::*,
};
impl Builder<'_> {
    pub(super) fn entry(&mut self, cell: Cell) {
        for y in 1..=3 {
            self.fill(Brick, [0, y, 0, y - 1, y, 7]);
            self.fill(Brick, [8 - y, y, 0, 7, y, 7]);
        }
        self.fill(Brick, [0, 1, 7, 7, 3, 7]);
        for x in [1, 5] {
            self.fill(Brick, [x, 1, 0, x + 1, 3, 0]);
        }
        if cell.open(NORTH) {
            self.fill(Flood, [3, 1, 7, 4, 2, 7]);
        }
        if cell.open(WEST) {
            self.fill(Flood, [0, 1, 3, 1, 2, 4]);
        }
        if cell.open(EAST) {
            self.fill(Flood, [6, 1, 3, 7, 2, 4]);
        }
    }

    pub(super) fn penthouse(&mut self) {
        self.fill(Brick, [2, -1, 2, 11, -1, 11]);
        for a in [0, 12] {
            self.fill(Gray, [a, -1, 0, a + 1, -1, 11]);
            self.fill(Gray, [2, -1, a, 11, -1, a + 1]);
        }
        self.ring(Brick, 0, 13, 13);
        for i in [2, 5, 8, 11] {
            self.point(Lamp, 0, 0, i);
            self.point(Lamp, 13, 0, i);
            self.point(Lamp, i, 0, 0);
        }
        self.fill(Brick, [4, 0, 9, 9, 0, 11]);
        for x in [3, 10] {
            self.fill(Brick, [x - 1, 0, 3, x + 1, 0, 9]);
            self.point(Brick, x, 0, 10);
            self.fill(Dark, [x, 0, 3, x, 0, 7]);
            for z in [2, 5, 8] {
                self.fill(Brick, [x, 0, z, x, 2, z]);
            }
        }
        for x in [5, 8] {
            self.point(Brick, x, 0, 8);
            self.fill(Brick, [x, 0, 10, x, 2, 10]);
        }
        self.fill(Dark, [6, 0, 10, 7, 0, 10]);
        self.fill(Dark, [6, -1, 7, 7, -1, 8]);
        self.fill(Flood, [6, -1, 3, 7, -1, 4]);
        self.elder(6, 1, 6);
    }

    fn cap(&mut self, raised: bool, cell: Cell) {
        if raised {
            self.floor(0, 0, cell);
        }
        if cell.roof() {
            self.fill(Ceiling, [1, 4, 1, 6, 4, 6]);
        }
    }
    pub(super) fn sponges(&mut self, raised: bool, cell: Cell, rng: &mut impl RandomSource) {
        self.cap(raised, cell);
        for x in 1..=6 {
            for z in 1..=6 {
                if rng.next_bounded(3) != 0 {
                    let y = if rng.next_bounded(4) == 0 { 2 } else { 3 };
                    self.fill(Sponge, [x, y, z, x, 3, z]);
                }
            }
        }
        self.striped(cell);
    }
    pub(super) fn simple(
        &mut self,
        raised: bool,
        cell: Cell,
        design: i32,
        rng: &mut impl RandomSource,
    ) {
        self.cap(raised, cell);
        let pillar = design != 0
            && rng.next_boolean()
            && !cell.open(DOWN)
            && !cell.open(UP)
            && cell.count() > 1;
        match design {
            0 => self.corner_lamps(cell),
            1 => self.lantern_posts(cell),
            _ => self.striped(cell),
        }
        if pillar {
            for (y, m) in [(1, Brick), (2, Gray), (3, Brick)] {
                self.fill(m, [3, y, 3, 4, y, 4]);
            }
        }
    }

    fn striped(&mut self, cell: Cell) {
        self.ring(Brick, 1, 7, 7);
        self.ring(Dark, 2, 7, 7);
        self.ring(Brick, 3, 7, 7);
        for i in [0, 7] {
            self.fill(Dark, [i, 1, 3, i, 2, 4]);
            self.fill(Dark, [3, 1, i, 4, 2, i]);
        }
        for (d, z) in [(SOUTH, 0), (NORTH, 7)] {
            if cell.open(d) {
                self.fill(Flood, [3, 1, z, 4, 2, z]);
            }
        }
        for (d, x) in [(WEST, 0), (EAST, 7)] {
            if cell.open(d) {
                self.fill(Flood, [x, 1, 3, x, 2, 4]);
            }
        }
    }
    fn corner_lamps(&mut self, cell: Cell) {
        for (x, u) in [(0, 0), (5, 7)] {
            for (z, v) in [(0, 0), (5, 7)] {
                for y in [1, 3] {
                    self.fill(Brick, [x, y, z, x + 2, y, z + 2]);
                }
                self.fill(Gray, [u, 2, z, u, 2, z + 2]);
                self.fill(Gray, [x, 2, v, x + 2, 2, v]);
                self.point(Lamp, x + 1, 2, z + 1);
            }
        }
        for (side, end, a, w) in [(WEST, SOUTH, 0, 0), (EAST, NORTH, 6, 7)] {
            if cell.open(side) {
                self.fill(Brick, [w, 3, 3, w, 3, 4]);
            } else {
                for y in [1, 3] {
                    self.fill(Brick, [a, y, 3, a + 1, y, 4]);
                }
                self.fill(Gray, [w, 2, 3, w, 2, 4]);
            }
            if cell.open(end) {
                self.fill(Brick, [3, 3, w, 4, 3, w]);
            } else {
                for y in [1, 3] {
                    self.fill(Brick, [3, y, a, 4, y, a + 1]);
                }
                self.fill(Gray, [3, 2, w, 4, 2, w]);
            }
        }
    }

    fn lantern_posts(&mut self, cell: Cell) {
        for (x, u, dx) in [(2, 0, 1), (5, 7, 6)] {
            for (z, v, dz) in [(2, 0, 1), (5, 7, 6)] {
                self.fill(Brick, [x, 1, z, x, 3, z]);
                self.point(Lamp, x, 2, z);
                self.fill(Brick, [u, 1, v, u, 3, v]);
                for (a, b) in [(u, dz), (dx, v)] {
                    self.fill(Brick, [a, 1, b, a, 3, b]);
                    self.point(Gray, a, 2, b);
                }
            }
        }
        for (side, end, w) in [(WEST, SOUTH, 0), (EAST, NORTH, 7)] {
            for (y, m) in [(1, Brick), (2, Gray), (3, Brick)] {
                if !cell.open(end) {
                    self.fill(m, [1, y, w, 6, y, w]);
                }
                if !cell.open(side) {
                    self.fill(m, [w, y, 1, w, y, 6]);
                }
            }
        }
    }

    pub(super) fn wing_room(&mut self, design: i32) {
        if design == 0 {
            for i in 0..4 {
                self.fill(Brick, [10 - i, 3 - i, 20 - i, 12 + i, 3 - i, 20]);
            }
            self.fill(Brick, [7, 0, 6, 15, 0, 16]);
            for x in [6, 16] {
                self.fill(Brick, [x, 0, 6, x, 3, 20]);
                for z in [18, 15, 12, 9] {
                    self.point(Lamp, x, 3, z);
                }
            }
            for x in [7, 15] {
                self.fill(Brick, [x, 1, 7, x, 1, 20]);
            }
            for x in [7, 13] {
                self.fill(Brick, [x, 1, 6, x + 2, 3, 6]);
            }
            for x in [8, 13] {
                self.fill(Brick, [x, 1, 7, x + 1, 1, 7]);
            }
            self.fill(Brick, [9, 0, 5, 13, 0, 5]);
            self.fill(Dark, [10, 0, 7, 12, 0, 7]);
            for x in [8, 14] {
                self.fill(Dark, [x, 0, 10, x, 0, 12]);
                self.point(Lamp, x, 3, 6);
            }
            for x in [10, 12] {
                for z in [10, 12] {
                    self.point(Lamp, x, 0, z);
                }
            }
            for x in [4, 18] {
                for z in [4, 18] {
                    self.fill(Brick, [x, 0, z, x, 2, z]);
                    self.point(Lamp, x, 1, z);
                }
            }
            for x in [9, 13] {
                self.point(Brick, x, 7, 20);
            }
            for x in [6, 15] {
                self.fill(Brick, [x, 0, 21, x + 1, 4, 21]);
            }
            self.elder(11, 2, 16);
        } else {
            self.fill(Brick, [9, 3, 18, 13, 3, 20]);
            for x in [9, 13] {
                self.fill(Brick, [x, 0, 18, x, 2, 18]);
                self.fill(Brick, [x, 4, 20, x, 6, 20]);
                self.point(Lamp, x, 5, 20);
            }
            self.fill(Brick, [7, 3, 7, 15, 3, 14]);
            for x in [10, 12] {
                for z in [10, 12] {
                    self.fill(Brick, [x, 0, z, x, 6, z]);
                    self.point(Lamp, x, 0, z);
                    self.point(Lamp, x, 4, z);
                }
            }
            for x in [8, 14] {
                for z in [7, 14] {
                    self.fill(Brick, [x, 0, z, x, 2, z]);
                }
                self.fill(Dark, [x, 3, 8, x, 3, 13]);
            }
            self.elder(11, 5, 13);
        }
    }
}
