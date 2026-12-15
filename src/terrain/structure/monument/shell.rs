//! The stepped exterior and foundation precede every fitted room.
use super::piece::{Builder, Material::*};

impl Builder<'_> {
    pub(super) fn exterior(&mut self) {
        self.fill(Flood, [0, 0, 0, 58, 25, 58]);
        self.wing(0, false);
        self.wing(33, true);
        self.entrance();
        self.roof();
        self.lower();
        self.middle();
        self.upper();
        for x in 0..7 {
            for z in 0..7 {
                if (x == 3 && z == 0) || (x != 0 && x != 6 && z != 0 && z != 6) {
                    continue;
                }
                for dx in 0..4 {
                    for dz in 0..4 {
                        self.support(x * 9 + dx, z * 9 + dz);
                    }
                }
            }
        }
        for i in 0..5 {
            let (a, b) = (-1 - i, 58 + i);
            for x in [a, b] {
                self.fill(Flood, [x, i * 2, a, x, 23, b]);
            }
            for z in [a, b] {
                self.fill(Flood, [a + 1, i * 2, z, b - 1, 23, z]);
            }
        }
    }
    fn wing(&mut self, x: i32, flip: bool) {
        if !self.intersects(x, 0, x + 23, 20) {
            return;
        }
        self.fill(Gray, [x, 0, 0, x + 24, 0, 20]);
        self.fill(Flood, [x, 1, 0, x + 24, 10, 20]);
        for i in 0..4 {
            for (u, y, z) in [
                (x + i, i + 1, i),
                (x + i + 7, i + 5, i + 7),
                (x + 17 - i, i + 5, i + 7),
                (x + 24 - i, i + 1, i),
            ] {
                self.fill(Brick, [u, y, z, u, y, 20]);
            }
            self.fill(Brick, [x + i + 1, i + 1, i, x + 23 - i, i + 1, i]);
            self.fill(Brick, [x + i + 8, i + 5, i + 7, x + 16 - i, i + 5, i + 7]);
        }
        self.fill(Gray, [x + 4, 4, 4, x + 6, 4, 20]);
        self.fill(Gray, [x + 7, 4, 4, x + 17, 4, 6]);
        self.fill(Gray, [x + 18, 4, 4, x + 20, 4, 20]);
        self.fill(Gray, [x + 11, 8, 11, x + 13, 8, 20]);
        for z in [12, 15, 18] {
            self.point(Brick, x + 12, 9, z);
        }
        let (left, right) = if flip {
            (x + 19, x + 5)
        } else {
            (x + 5, x + 19)
        };
        for z in [20, 17, 14, 11, 8, 5] {
            self.point(Brick, left, 5, z);
        }
        for z in [19, 16, 13, 10, 7, 5] {
            self.point(Brick, right, 5, z);
        }
        for i in 0..4 {
            self.point(Brick, x + if flip { 7 + i * 3 } else { 17 - i * 3 }, 5, 5);
        }
        self.fill(Gray, [x + 11, 1, 12, x + 13, 7, 12]);
        self.fill(Gray, [x + 12, 1, 11, x + 12, 7, 13]);
    }
    fn entrance(&mut self) {
        if self.intersects(22, 5, 35, 17) {
            self.fill(Flood, [25, 0, 0, 32, 8, 20]);
            for z in [5, 9, 13, 17] {
                for (x, d) in [(24, 1), (33, -1)] {
                    self.fill(Brick, [x, 2, z, x, 4, z]);
                    for j in [1, 2] {
                        self.point(Brick, x - j * d, 4, z);
                    }
                    self.point(Brick, x + d, 5, z);
                    self.point(Brick, x + 2 * d, 6, z);
                    self.point(Lamp, x + 2 * d, 5, z);
                }
                self.fill(Gray, [27, 6, z, 30, 6, z]);
            }
        }
        if !self.intersects(15, 20, 42, 21) {
            return;
        }
        self.fill(Gray, [15, 0, 21, 42, 0, 21]);
        self.fill(Flood, [26, 1, 21, 31, 3, 21]);
        for (x, y) in [
            (21, 12),
            (17, 11),
            (16, 10),
            (15, 9),
            (15, 8),
            (15, 7),
            (16, 6),
            (17, 5),
            (21, 4),
        ] {
            self.fill(Gray, [x, y, 21, 57 - x, y, 21]);
        }
        for x in [22, 31] {
            self.fill(Gray, [x, 3, 21, x + 4, 3, 21]);
        }
        for x in [23, 32] {
            self.fill(Gray, [x, 2, 21, x + 2, 2, 21]);
        }
        self.fill(Brick, [28, 4, 20, 29, 4, 21]);
        for (x, d) in [(28, -1), (29, 1)] {
            for i in 1..4 {
                self.point(Brick, x + i * d, 4 - i, 21);
            }
            for i in 0..7 {
                self.point(Dark, x + i * d, 6 + i, 21);
            }
            for i in 0..4 {
                self.point(Dark, x + i * d, 9 + i, 21);
            }
            self.point(Dark, x, 12, 21);
            for i in [6, 8, 10] {
                self.fill(Dark, [x + i * d, 8, 21, x + i * d, 9, 21]);
            }
        }
        self.fill(Flood, [15, 13, 21, 42, 15, 21]);
        for (a, b, h) in [
            (15, 15, 6),
            (16, 16, 5),
            (17, 20, 4),
            (21, 21, 3),
            (22, 22, 2),
            (23, 24, 1),
            (42, 42, 6),
            (41, 41, 5),
            (37, 40, 4),
            (36, 36, 3),
            (33, 34, 1),
            (35, 35, 2),
        ] {
            self.fill(Flood, [a, 1, 21, b, h, 21]);
        }
    }
    fn roof(&mut self) {
        if !self.intersects(21, 21, 36, 36) {
            return;
        }
        self.fill(Gray, [21, 0, 22, 36, 0, 36]);
        self.fill(Flood, [21, 1, 22, 36, 23, 36]);
        for i in 0..4 {
            let (a, b, y) = (21 + i, 36 - i, 13 + i);
            for z in [a, b] {
                self.fill(Brick, [a, y, z, b, y, z]);
            }
            for x in [a, b] {
                self.fill(Brick, [x, y, a + 1, x, y, b - 1]);
            }
        }
        self.fill(Gray, [25, 16, 25, 32, 16, 32]);
        for (x, u) in [(25, 1), (32, -1)] {
            for (z, v) in [(25, 1), (32, -1)] {
                self.fill(Brick, [x, 17, z, x, 19, z]);
                self.point(Brick, x + u, 20, z + v);
                self.point(Brick, x + u * 2, 21, z + v * 2);
                self.point(Lamp, x + u * 2, 20, z + v * 2);
            }
        }
        for i in [27, 30] {
            self.fill(Gray, [28, 21, i, 29, 21, i]);
            self.fill(Gray, [i, 21, 28, i, 21, 29]);
        }
    }
    fn lower(&mut self) {
        for (a, x, d) in [(0, 0, 1), (51, 57, -1)] {
            if !self.intersects(a, 21, if x == 0 { 6 } else { 58 }, 58) {
                continue;
            }
            let c = x + 5 * d;
            self.fill(Gray, [a, 0, 21, a + 6, 0, 57]);
            self.fill(Flood, [a, 1, 21, a + 6, 7, 57]);
            self.fill(Gray, [c - 1, 4, 21, c + 1, 4, 53]);
            for i in 0..4 {
                self.fill(Brick, [x + i * d, i + 1, 21, x + i * d, i + 1, 57 - i]);
            }
            for z in (23..53).step_by(3) {
                self.point(Brick, c, 5, z);
            }
            self.point(Brick, c, 5, 52);
            self.fill(Gray, [c - 1, 1, 52, c + 1, 3, 52]);
            self.fill(Gray, [c, 1, 51, c, 3, 53]);
        }
        if self.intersects(0, 51, 57, 57) {
            self.fill(Gray, [7, 0, 51, 50, 0, 57]);
            self.fill(Flood, [7, 1, 51, 50, 10, 57]);
            for i in 0..4 {
                self.fill(Brick, [i + 1, i + 1, 57 - i, 56 - i, i + 1, 57 - i]);
            }
        }
    }
    fn middle(&mut self) {
        for (a, x, d) in [(7, 7, 1), (44, 50, -1)] {
            if !self.intersects(a, 21, a + 6, if x == 7 { 50 } else { 54 }) {
                continue;
            }
            let c = x + 5 * d;
            self.fill(Gray, [a, 0, 21, a + 6, 0, 50]);
            self.fill(Flood, [a, 1, 21, a + 6, 10, 50]);
            self.fill(Gray, [c - 1, 8, 21, c + 1, 8, 53]);
            for i in 0..4 {
                self.fill(Brick, [x + i * d, i + 5, 21, x + i * d, i + 5, 54]);
            }
            for z in (21..=45).step_by(3) {
                self.point(Brick, c, 9, z);
            }
        }
        if !self.intersects(8, 44, 49, 54) {
            return;
        }
        self.fill(Gray, [14, 0, 44, 43, 0, 50]);
        self.fill(Flood, [14, 1, 44, 43, 10, 50]);
        for x in (12..=45).step_by(3) {
            for z in [45, 52] {
                self.point(Brick, x, 9, z);
            }
            if matches!(x, 12 | 18 | 24 | 33 | 39 | 45) {
                for (y, z) in [
                    (9, 47),
                    (9, 50),
                    (10, 45),
                    (10, 46),
                    (10, 51),
                    (10, 52),
                    (11, 47),
                    (11, 50),
                    (12, 48),
                    (12, 49),
                ] {
                    self.point(Brick, x, y, z);
                }
            }
        }
        for i in 0..3 {
            self.fill(Gray, [8 + i, 5 + i, 54, 49 - i, 5 + i, 54]);
        }
        self.fill(Brick, [11, 8, 54, 46, 8, 54]);
        self.fill(Gray, [14, 8, 44, 43, 8, 53]);
    }
    fn upper(&mut self) {
        for (a, x, d) in [(14, 14, 1), (37, 43, -1)] {
            if !self.intersects(a, 21, a + 6, 43) {
                continue;
            }
            let c = x + d * 5;
            self.fill(Gray, [a, 0, 21, a + 6, 0, 43]);
            self.fill(Flood, [a, 1, 22, a + 6, 14, 43]);
            self.fill(Gray, [c - 1, 12, 22, c + 1, 12, 39]);
            self.fill(Brick, [c - 1, 12, 21, c + 1, 12, 21]);
            for i in 0..4 {
                self.fill(Brick, [x + i * d, i + 9, 21, x + i * d, i + 9, 43 - i]);
            }
            for z in (23..=39).step_by(3) {
                self.point(Brick, c, 13, z);
            }
        }
        if self.intersects(15, 37, 42, 43) {
            self.fill(Gray, [21, 0, 37, 36, 0, 43]);
            self.fill(Flood, [21, 1, 37, 36, 14, 43]);
            self.fill(Gray, [21, 12, 37, 36, 12, 39]);
            for i in 0..4 {
                self.fill(Brick, [15 + i, i + 9, 43 - i, 42 - i, i + 9, 43 - i]);
            }
            for x in (21..=36).step_by(3) {
                self.point(Brick, x, 13, 38);
            }
        }
    }
}
