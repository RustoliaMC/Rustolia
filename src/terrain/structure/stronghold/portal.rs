//! StrongholdPieces.PortalRoom.postProcess.
use super::*;

impl Builder<'_> {
    pub(super) fn portal(&mut self) -> io::Result<()> {
        self.stone([0, 0, 0], [10, 7, 15], false)?;
        self.door(Door::Grates, [4, 1, 0])?;
        for (lo, hi) in [
            ([1, 6, 1], [1, 6, 14]),
            ([9, 6, 1], [9, 6, 14]),
            ([2, 6, 1], [8, 6, 2]),
            ([2, 6, 14], [8, 6, 14]),
            ([1, 1, 1], [2, 1, 4]),
            ([8, 1, 1], [9, 1, 4]),
        ] {
            self.stone(lo, hi, false)?;
        }
        for x in [1, 9] {
            self.fill([x, 1, 1], [x, 1, 3], "lava")?;
        }
        self.stone([3, 1, 8], [7, 1, 12], false)?;
        self.fill([4, 1, 9], [6, 1, 11], "lava")?;
        let ns = [("north", "true"), ("south", "true")];
        let we = [("west", "true"), ("east", "true")];
        for z in (3..14).step_by(2) {
            for x in [0, 10] {
                for y in 3..=4 {
                    self.state([x, y, z], "iron_bars", &ns)?;
                }
            }
        }
        for x in (2..9).step_by(2) {
            for y in 3..=4 {
                self.state([x, y, 15], "iron_bars", &we)?;
            }
        }
        for y in 1..=3 {
            self.stone([4, y, y + 4], [6, y, 7], false)?;
        }
        for x in 4..=6 {
            for y in 1..=3 {
                self.state([x, y, y + 3], "stone_brick_stairs", &[("facing", "north")])?;
            }
        }
        // All twelve rolls occur on every intersecting chunk's stream.
        let eyes: [bool; 12] = std::array::from_fn(|_| self.rng.next_float() > 0.9);
        for (i, eye) in eyes.into_iter().enumerate() {
            let k = (i % 3) as i32;
            let (pos, face) = match i / 3 {
                0 => ([4 + k, 3, 8], "north"),
                1 => ([4 + k, 3, 12], "south"),
                2 => ([3, 3, k + 9], "east"),
                _ => ([7, 3, k + 9], "west"),
            };
            self.state(
                pos,
                "end_portal_frame",
                &[
                    ("facing", face),
                    ("eye", if eye { "true" } else { "false" }),
                ],
            )?;
        }
        if eyes.into_iter().all(|v| v) {
            for z in 9..=11 {
                for x in 4..=6 {
                    self.special([x, 3, z], "end_portal")?;
                }
            }
        }
        self.special([5, 3, 6], "spawner")
    }
}
