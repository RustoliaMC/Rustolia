//! StrongholdPieces passageways in piece-local coordinates.
use super::*;

impl Builder<'_> {
    fn passage(&mut self, entry_y: i32, end_z: i32) -> io::Result<()> {
        self.stone([0, 0, 0], [4, entry_y + 3, end_z], true)?;
        self.door(self.piece.door, [1, entry_y, 0])?;
        self.door(Door::Opening, [1, 1, end_z])
    }

    pub(super) fn straight(&mut self) -> io::Result<()> {
        self.passage(1, 6)?;
        // maybeGenerateBlock draws before clipping to the decorating chunk.
        for z in [1, 5] {
            for (x, facing) in [(1, "east"), (3, "west")] {
                if self.rng.next_float() < 0.1 {
                    self.state([x, 2, z], "wall_torch", &[("facing", facing)])?;
                }
            }
        }
        if self.piece.left {
            self.fill([0, 1, 2], [0, 3, 4], "cave_air")?;
        }
        if self.piece.right {
            self.fill([4, 1, 2], [4, 3, 4], "cave_air")?;
        }
        Ok(())
    }

    pub(super) fn prison(&mut self) -> io::Result<()> {
        self.stone([0, 0, 0], [8, 4, 10], true)?;
        self.door(self.piece.door, [1, 1, 0])?;
        self.fill([1, 1, 10], [3, 3, 10], "cave_air")?;
        for z in [1, 3, 7, 9] {
            self.stone([4, 1, z], [4, 3, z], false)?;
        }
        let ns = [("north", "true"), ("south", "true")];
        let ew = [("west", "true"), ("east", "true")];
        for y in 1..=3 {
            self.state([4, y, 4], "iron_bars", &ns)?;
            self.state([4, y, 5], "iron_bars", &[ns[0], ns[1], ew[1]])?;
            self.state([4, y, 6], "iron_bars", &ns)?;
            for x in 5..=7 {
                self.state([x, y, 5], "iron_bars", &ew)?;
            }
        }
        for z in [2, 8] {
            self.state([4, 3, z], "iron_bars", &ns)?;
        }
        for z in [2, 8] {
            for (y, half) in [(1, "lower"), (2, "upper")] {
                self.state(
                    [4, y, z],
                    "iron_door",
                    &[("facing", "west"), ("half", half)],
                )?;
            }
        }
        Ok(())
    }

    fn turn(&mut self, left: bool) -> io::Result<()> {
        self.stone([0, 0, 0], [4, 4, 4], true)?;
        self.door(self.piece.door, [1, 1, 0])?;
        // North and east use the opposite local side from south and west.
        let x = if left == matches!(self.piece.face, 2 | 3) {
            0
        } else {
            4
        };
        self.fill([x, 1, 1], [x, 3, 3], "cave_air")
    }

    pub(super) fn left(&mut self) -> io::Result<()> {
        self.turn(true)
    }

    pub(super) fn right(&mut self) -> io::Result<()> {
        self.turn(false)
    }

    pub(super) fn straight_stairs(&mut self) -> io::Result<()> {
        self.passage(7, 7)?;
        for z in 1..=6 {
            for x in 1..=3 {
                self.state([x, 7 - z, z], "cobblestone_stairs", &[("facing", "south")])?;
            }
            if z < 6 {
                self.fill([1, 6 - z, z], [3, 6 - z, z], "stone_bricks")?;
            }
        }
        Ok(())
    }

    pub(super) fn stairs(&mut self) -> io::Result<()> {
        self.passage(7, 4)?;
        // Each spiral step starts on a full block and drops half a block
        // to a slab supported one block lower, except the last floor slab.
        for (start, [x, y, z]) in [
            ([2, 6, 1], [1, 6, 1]),
            ([1, 5, 2], [1, 5, 3]),
            ([2, 4, 3], [3, 4, 3]),
            ([3, 3, 2], [3, 3, 1]),
            ([2, 2, 1], [1, 2, 1]),
            ([1, 1, 2], [1, 1, 3]),
        ] {
            self.block(start, "stone_bricks")?;
            if y > 1 {
                self.block([x, y - 1, z], "stone_bricks")?;
            }
            self.block([x, y, z], "smooth_stone_slab")?;
        }
        Ok(())
    }

    pub(super) fn chest_corridor(&mut self) -> io::Result<()> {
        self.passage(1, 6)?;
        self.fill([3, 1, 2], [3, 1, 4], "stone_bricks")?;
        for at in [[3, 1, 1], [3, 1, 5], [3, 2, 2], [3, 2, 4]] {
            self.block(at, "stone_brick_slab")?;
        }
        self.fill([2, 1, 2], [2, 1, 4], "stone_brick_slab")?;
        self.chest([3, 2, 3], "stronghold_corridor")
    }

    pub(super) fn filler(&mut self) -> io::Result<()> {
        for z in 0..self.piece.length() {
            for y in 0..=4 {
                for x in 0..=4 {
                    let outer = x == 0 || x == 4 || y == 0 || y == 4;
                    self.block([x, y, z], if outer { "stone_bricks" } else { "cave_air" })?;
                }
            }
        }
        Ok(())
    }
}
