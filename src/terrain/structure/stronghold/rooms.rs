//! StrongholdPieces.RoomCrossing, FiveCrossing and Library, in local coordinates.
use super::*;

impl Builder<'_> {
    pub(super) fn room(&mut self) -> io::Result<()> {
        self.stone([0, 0, 0], [10, 6, 10], true)?;
        self.door(self.piece.door, [4, 1, 0])?;
        self.fill([4, 1, 10], [6, 3, 10], "cave_air")?;
        for x in [0, 10] {
            self.fill([x, 1, 4], [x, 3, 6], "cave_air")?;
        }
        match self.piece.room_type {
            0 => {
                self.fill([5, 1, 5], [5, 3, 5], "stone_bricks")?;
                for (x, z, facing) in [
                    (4, 5, "west"),
                    (6, 5, "east"),
                    (5, 4, "south"),
                    (5, 6, "north"),
                ] {
                    self.state([x, 3, z], "wall_torch", &[("facing", facing)])?;
                }
                for x in [4, 6] {
                    self.fill([x, 1, 4], [x, 1, 6], "smooth_stone_slab")?;
                }
                for z in [4, 6] {
                    self.block([5, 1, z], "smooth_stone_slab")?;
                }
            }
            1 => {
                for i in 3..=7 {
                    for pos in [[3, 1, i], [7, 1, i], [i, 1, 3], [i, 1, 7]] {
                        self.block(pos, "stone_bricks")?;
                    }
                }
                self.fill([5, 1, 5], [5, 3, 5], "stone_bricks")?;
                self.block([5, 4, 5], "water")?;
            }
            2 => self.crossing_loft()?,
            // Types 3 and 4 are empty crossings.
            _ => {}
        }
        Ok(())
    }

    fn crossing_loft(&mut self) -> io::Result<()> {
        for z in 1..=9 {
            for x in [1, 9] {
                self.block([x, 3, z], "cobblestone")?;
            }
        }
        for x in 1..=9 {
            for z in [1, 9] {
                self.block([x, 3, z], "cobblestone")?;
            }
        }
        for y in [1, 3] {
            for [x, z] in [[5, 4], [5, 6], [4, 5], [6, 5]] {
                self.block([x, y, z], "cobblestone")?;
            }
        }
        for y in 1..=3 {
            for z in [4, 6] {
                for x in [4, 6] {
                    self.block([x, y, z], "cobblestone")?;
                }
            }
        }
        self.state([5, 3, 5], "wall_torch", &[("facing", "north")])?;
        for z in 2..=8 {
            self.fill([2, 3, z], [3, 3, z], "oak_planks")?;
            if !(4..=6).contains(&z) {
                self.fill([4, 3, z], [6, 3, z], "oak_planks")?;
            }
            self.fill([7, 3, z], [8, 3, z], "oak_planks")?;
        }
        for y in 1..=3 {
            self.state([9, y, 3], "ladder", &[("facing", "west")])?;
        }
        self.chest([3, 4, 8], "stronghold_crossing")
    }

    pub(super) fn five(&mut self) -> io::Result<()> {
        self.stone([0, 0, 0], [9, 8, 10], true)?;
        self.door(self.piece.door, [4, 3, 0])?;
        for (open, x, y, z) in [
            (self.piece.left, 0, 3, 1),
            (self.piece.right, 9, 3, 1),
            (self.piece.left_high, 0, 5, 7),
            (self.piece.right_high, 9, 5, 7),
        ] {
            if open {
                self.fill([x, y, z], [x, y + 2, z + 2], "cave_air")?;
            }
        }
        self.fill([5, 1, 10], [7, 3, 10], "cave_air")?;
        self.stone([1, 2, 1], [8, 2, 6], false)?;
        self.stone([4, 1, 5], [4, 4, 9], false)?;
        self.stone([8, 1, 5], [8, 4, 9], false)?;
        self.stone([1, 4, 7], [3, 4, 9], false)?;
        self.stone([1, 3, 5], [3, 3, 6], false)?;
        self.fill([1, 3, 4], [3, 3, 4], "smooth_stone_slab")?;
        self.fill([1, 4, 6], [3, 4, 6], "smooth_stone_slab")?;
        self.stone([5, 1, 7], [7, 1, 8], false)?;
        self.fill([5, 1, 9], [7, 1, 9], "smooth_stone_slab")?;
        self.fill([5, 2, 7], [7, 2, 7], "smooth_stone_slab")?;
        self.fill([4, 5, 7], [4, 5, 9], "smooth_stone_slab")?;
        self.fill([8, 5, 7], [8, 5, 9], "smooth_stone_slab")?;
        for x in 5..=7 {
            for z in 7..=9 {
                self.state([x, 5, z], "smooth_stone_slab", &[("type", "double")])?;
            }
        }
        self.state([6, 5, 6], "wall_torch", &[("facing", "south")])
    }

    pub(super) fn library(&mut self) -> io::Result<()> {
        let tall = self.piece.tall();
        self.stone([0, 0, 0], [13, if tall { 10 } else { 5 }, 14], true)?;
        self.door(self.piece.door, [4, 1, 0])?;
        // generateMaybeBox rolls all 520 candidates in y,x,z order before
        // clipping individual placements to the decorating chunk.
        for y in 1..=4 {
            for x in 2..=11 {
                for z in 1..=13 {
                    if self.rng.next_float() <= 0.07 {
                        self.block([x, y, z], "cobweb")?;
                    }
                }
            }
        }
        for z in 1..=13 {
            let pillar = (z - 1) % 4 == 0;
            let material = if pillar { "oak_planks" } else { "bookshelf" };
            for x in [1, 12] {
                self.fill([x, 1, z], [x, 4, z], material)?;
            }
            if pillar {
                self.state([2, 3, z], "wall_torch", &[("facing", "east")])?;
                self.state([11, 3, z], "wall_torch", &[("facing", "west")])?;
            }
            if tall {
                for x in [1, 12] {
                    self.fill([x, 6, z], [x, 9, z], material)?;
                }
            }
        }
        for z in (3..12).step_by(2) {
            for x in [3, 6, 9] {
                self.fill([x, 1, z], [x + 1, 3, z], "bookshelf")?;
            }
        }
        if tall {
            self.library_gallery()?;
        }
        self.chest([3, 3, 5], "stronghold_library")?;
        if tall {
            self.block([12, 9, 1], "cave_air")?;
            self.chest([12, 8, 1], "stronghold_library")?;
        }
        Ok(())
    }

    fn library_gallery(&mut self) -> io::Result<()> {
        self.fill([1, 5, 1], [3, 5, 13], "oak_planks")?;
        self.fill([10, 5, 1], [12, 5, 13], "oak_planks")?;
        self.fill([4, 5, 1], [9, 5, 2], "oak_planks")?;
        self.fill([4, 5, 12], [9, 5, 13], "oak_planks")?;
        for pos in [[9, 5, 11], [8, 5, 11], [9, 5, 10]] {
            self.block(pos, "oak_planks")?;
        }
        let n = ("north", "true");
        let s = ("south", "true");
        let w = ("west", "true");
        let e = ("east", "true");
        for (x, end) in [(3, 11), (10, 9)] {
            for z in 3..=end {
                self.state([x, 6, z], "oak_fence", &[n, s])?;
            }
        }
        for (z, end) in [(2, 9), (12, 7)] {
            for x in 4..=end {
                self.state([x, 6, z], "oak_fence", &[w, e])?;
            }
        }
        self.state([3, 6, 2], "oak_fence", &[n, e])?;
        self.state([3, 6, 12], "oak_fence", &[s, e])?;
        self.state([10, 6, 2], "oak_fence", &[n, w])?;
        for i in 0..=2 {
            self.state([8 + i, 6, 12 - i], "oak_fence", &[s, w])?;
            if i != 2 {
                self.state([8 + i, 6, 11 - i], "oak_fence", &[n, e])?;
            }
        }
        for y in 1..=7 {
            self.state([10, y, 13], "ladder", &[("facing", "south")])?;
        }

        // Chandelier.
        for y in [9, 8] {
            self.state([6, y, 7], "oak_fence", &[e])?;
            self.state([7, y, 7], "oak_fence", &[w])?;
        }
        for x in [6, 7] {
            self.state([x, 7, 7], "oak_fence", &[n, s, w, e])?;
        }
        self.state([5, 7, 7], "oak_fence", &[e])?;
        self.state([8, 7, 7], "oak_fence", &[w])?;
        for (x, side) in [(6, e), (7, w)] {
            self.state([x, 7, 6], "oak_fence", &[side, n])?;
            self.state([x, 7, 8], "oak_fence", &[side, s])?;
        }
        for [x, z] in [[5, 7], [8, 7], [6, 6], [6, 8], [7, 6], [7, 8]] {
            self.block([x, 8, z], "torch")?;
        }
        Ok(())
    }
}
