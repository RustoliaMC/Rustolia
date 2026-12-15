//! BlockColumnFeature checks one cell beyond each candidate and trims
//! lower-priority layers first. These three columns all prioritize the tip.
use super::*;

fn fit(grid: &Grid, mut pos: Pos, dy: i32, desired: i32, water: Option<u32>) -> i32 {
    for placed in 0..desired {
        pos[1] += dy;
        let next = grid.state(pos);
        if !next.plant.air_tag && Some(next.block) != water {
            return placed;
        }
    }
    desired
}

pub(super) struct CaveVines {
    body: [u32; 2],
    heads: [[u32; 3]; 2],
}

impl CaveVines {
    pub(super) fn read(registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut body = [0; 2];
        let mut heads = [[0; 3]; 2];
        for (i, berries) in ["false", "true"].into_iter().enumerate() {
            body[i] = properties(
                registry,
                "minecraft:cave_vines_plant",
                &[("berries", berries)],
            )?;
            for (j, age) in ["23", "24", "25"].into_iter().enumerate() {
                heads[i][j] = properties(
                    registry,
                    "minecraft:cave_vines",
                    &[("age", age), ("berries", berries)],
                )?;
            }
        }
        Ok(Self { body, heads })
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, mut pos: Pos, moss: bool) {
        let body = if moss {
            if random.next_bounded(6) < 5 {
                random.next_bounded(4)
            } else {
                1 + random.next_bounded(7)
            }
        } else {
            match random.next_bounded(15) {
                0..=1 => random.next_bounded(20),
                2..=4 => random.next_bounded(3),
                _ => random.next_bounded(7),
            }
        };
        let count = fit(grid, pos, -1, body + 1, None);
        for i in 0..count {
            let berries = usize::from(random.next_bounded(5) == 4);
            let state = if i + 1 == count {
                self.heads[berries][random.next_bounded(3) as usize]
            } else {
                self.body[berries]
            };
            grid.set(pos, state);
            pos[1] -= 1;
        }
    }
}

pub(super) struct Dripleaf {
    water: u32,
    water_block: u32,
    supports: Vec<u32>,
    small: [[[u32; 2]; 2]; 4],
    big: [[[u32; 2]; 2]; 4],
}

impl Dripleaf {
    pub(super) fn read(root: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let mut small = [[[0; 2]; 2]; 4];
        let mut big = [[[0; 2]; 2]; 4];
        for (i, facing) in ["east", "west", "south", "north"].into_iter().enumerate() {
            for (j, wet) in ["false", "true"].into_iter().enumerate() {
                for (k, half) in ["lower", "upper"].into_iter().enumerate() {
                    small[i][j][k] = properties(
                        registry,
                        "minecraft:small_dripleaf",
                        &[("facing", facing), ("waterlogged", wet), ("half", half)],
                    )?;
                }
                big[i][j][0] = properties(
                    registry,
                    "minecraft:big_dripleaf_stem",
                    &[("facing", facing), ("waterlogged", wet)],
                )?;
                big[i][j][1] = properties(
                    registry,
                    "minecraft:big_dripleaf",
                    &[("facing", facing), ("waterlogged", wet), ("tilt", "none")],
                )?;
            }
        }
        Ok(Self {
            small,
            big,
            water: state(registry, "minecraft:water")?,
            water_block: block_id(registry, "minecraft:water")?,
            supports: list(&root["tags"]["minecraft:supports_small_dripleaf"])?
                .iter()
                .map(|id| block_id(registry, text(id)?))
                .collect::<io::Result<_>>()?,
        })
    }

    pub(super) fn fill(&self, grid: &mut Grid, surface: &mut Vec<Pos>) {
        // Test every face before filling any of the pool. Adjacent cells
        // still contain clay during this pass.
        surface.retain(|&[x, y, z]| {
            [
                ([x, y, z - 1], 3),
                ([x + 1, y, z], 4),
                ([x, y, z + 1], 2),
                ([x - 1, y, z], 5),
                ([x, y - 1, z], 1),
            ]
            .into_iter()
            .all(|(p, face)| grid.state(p).plant.faces & (1 << face) != 0)
        });
        super::patch::hash_order(surface);
        for &pos in surface.iter() {
            grid.set(pos, self.water);
        }
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, mut pos: Pos, pool: bool) {
        let choice = random.next_bounded(5);
        if choice == 0 {
            // The weighted small plant provider lists north before south,
            // unlike the order of the big dripleaf feature choices.
            let facing = [0, 1, 3, 2][random.next_bounded(4) as usize];
            let [x, y, z] = pos;
            let below = grid.state([x, y - 1, z]);
            let wet = grid.state(pos).water;
            if !(self.supports.contains(&below.block) || (wet && below.plant.vegetation)) {
                return;
            }
            let above = [x, y + 1, z];
            let upper = grid.state(above);
            if !upper.air && (upper.plant.fluid || !upper.plant.replaceable) {
                return;
            }
            let top = self.small[facing][usize::from(upper.plant.water)][1];
            grid.set(pos, self.small[facing][usize::from(wet)][0]);
            grid.set(above, top);
        } else {
            let stem = if random.next_bounded(3) < 2 {
                random.next_bounded(5)
            } else {
                0
            };
            let count = fit(grid, pos, 1, stem + 1, Some(self.water_block));
            for i in 0..count {
                let id = self.big[(choice - 1) as usize][usize::from(pool && i == 0)]
                    [usize::from(i + 1 == count)];
                grid.set(pos, id);
                pos[1] += 1;
            }
        }
    }
}
