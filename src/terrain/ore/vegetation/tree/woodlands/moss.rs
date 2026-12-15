//! PaleMossDecorator, its floor patch and MossyCarpetBlock.placeAt.
use super::*;
use crate::random::PositionalRandomFactory;
use crate::terrain::ore::vegetation::lush::Ground;

pub(super) struct Moss {
    leaves: f32,
    trunk: f32,
    ground: f32,
    hanging: [u32; 2],
    patch: PatchStates,
}

pub(in crate::terrain::ore) struct PatchStates {
    ground: Ground,
    short: u32,
    tall: [u32; 2],
    bottom: [u32; 81],
    top: [u32; 16],
}

impl Moss {
    pub(super) fn read(d: &Value, root: &Value, registry: &RegistrySnapshot) -> io::Result<Self> {
        let tip = |value| {
            registry
                .block_state_id("minecraft:pale_hanging_moss", &[("tip", value)])
                .ok_or_else(|| invalid("missing hanging moss"))
        };
        Ok(Self {
            leaves: float(&d["leaves_probability"])?,
            trunk: float(&d["trunk_probability"])?,
            ground: float(&d["ground_probability"])?,
            hanging: [tip("false")?, tip("true")?],
            patch: PatchStates::read(root, registry)?,
        })
    }

    pub(super) fn place(
        &self,
        tree: &Tree,
        grid: &mut Grid,
        random: &mut Random,
        logs: &[Pos],
        leaves: &[Pos],
        decorations: &mut HashSet<Pos>,
    ) {
        let mut shuffled = logs.to_vec();
        shuffle(&mut shuffled, random);
        let Some(&[x, y, z]) = shuffled.iter().min_by_key(|p| p[1]) else {
            return;
        };
        if random.next_float() < self.ground {
            self.patch.place(tree, grid, random, [x, y + 1, z]);
        }
        for (points, chance) in [(logs, self.trunk), (leaves, self.leaves)] {
            for &[x, y, z] in points {
                let mut pos = [x, y - 1, z];
                if random.next_float() >= chance || !grid.air(pos) {
                    continue;
                }
                while pos[1] > grid.decorator.min_y
                    && grid.air([x, pos[1] - 1, z])
                    && random.next_float() >= 0.5
                {
                    grid.set(pos, self.hanging[0]);
                    decorations.insert(pos);
                    pos[1] -= 1;
                }
                grid.set(pos, self.hanging[1]);
                decorations.insert(pos);
            }
        }
    }
}

impl PatchStates {
    pub(in crate::terrain::ore) fn read(
        root: &Value,
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let get = |name| {
            registry
                .default_block_state(name)
                .ok_or_else(|| invalid("missing moss patch state"))
        };
        let half = |v| {
            registry
                .block_state_id("minecraft:tall_grass", &[("half", v)])
                .ok_or_else(|| invalid("missing tall grass"))
        };
        let mut bottom = [0u32; 81];
        let mut top = [0u32; 16];
        for (base, states) in [(true, bottom.as_mut_slice()), (false, top.as_mut_slice())] {
            for (mut index, id) in states.iter_mut().enumerate() {
                let mut side = || {
                    let radix = if base { 3 } else { 2 };
                    let value = ["none", "low", "tall"][index % radix];
                    index /= radix;
                    value
                };
                *id = registry
                    .block_state_id(
                        "minecraft:pale_moss_carpet",
                        &[
                            ("bottom", if base { "true" } else { "false" }),
                            ("north", side()),
                            ("east", side()),
                            ("south", side()),
                            ("west", side()),
                        ],
                    )
                    .ok_or_else(|| invalid("missing pale moss carpet"))?;
            }
        }
        Ok(Self {
            ground: Ground::pale(root, registry)?,
            short: get("minecraft:short_grass")?,
            tall: [half("lower")?, half("upper")?],
            bottom,
            top,
        })
    }

    pub(in crate::terrain::ore) fn place(
        &self,
        tree: &Tree,
        grid: &mut Grid,
        random: &mut Random,
        pos: Pos,
    ) -> bool {
        let surface = self.ground.surface(grid, random, pos, false);
        for &[x, y, z] in &surface {
            if random.next_float() >= 0.3 {
                continue;
            }
            let pos = [x, y + 1, z];
            match random.next_bounded(60) {
                0..=24 => self.carpet(tree, grid, pos),
                25..=49 => grid.set(pos, self.short),
                _ => {
                    let above = [x, y + 2, z];
                    let old = grid.state(above);
                    if old.air || (old.plant.replaceable && !old.plant.fluid) {
                        grid.set(pos, self.tall[0]);
                        grid.set(above, self.tall[1]);
                    }
                }
            }
        }
        !surface.is_empty()
    }

    fn carpet(&self, tree: &Tree, grid: &mut Grid, pos @ [x, y, z]: Pos) {
        let above = [x, y + 1, z];
        let topper = grid.state(above).plant.replaceable;
        let mut bottom = 0;
        let mut top = 0;
        for (i, [dx, dz, face]) in [[0, -1, 3], [1, 0, 4], [0, 1, 2], [-1, 0, 5]]
            .into_iter()
            .enumerate()
        {
            if tree.info(grid, [x + dx, y, z + dz]).support & (1 << face) == 0 {
                continue;
            }
            let tall = topper
                && tree.info(grid, [x + dx, y + 1, z + dz]).support & (1 << face) != 0
                && region_bit(grid);
            if tall {
                top |= 1 << i;
            }
            bottom += (1 + usize::from(tall)) * 3usize.pow(i as u32);
        }
        grid.set(pos, self.bottom[bottom]);
        if top != 0 {
            grid.set(above, self.top[top]);
        }
    }
}

fn region_bit(grid: &mut Grid) -> bool {
    let cx = grid.nw_x + (grid.center % grid.width) as i32;
    let cz = grid.nw_z + (grid.center / grid.width) as i32;
    let seed = grid.decorator.seed;
    grid.region_random
        .get_or_insert_with(|| {
            XoroshiroRandomSource::new(seed)
                .fork_positional()
                .from_hash_of("minecraft:worldgen_region_random")
                .fork_positional()
                .at(cx << 4, 0, cz << 4)
        })
        .next_boolean()
}
