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
        Ok(Self {
            ground: Ground::pale(root, registry)?,
            short: get("minecraft:short_grass")?,
            tall: [half("lower")?, half("upper")?],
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
                0..=24 => tree.carpet.place(tree, grid, pos),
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
}

const CARPET: &str = "minecraft:pale_moss_carpet";
const SIDES: [[i32; 3]; 4] = [[0, -1, 3], [1, 0, 4], [0, 1, 2], [-1, 0, 5]];

pub(in crate::terrain::ore::vegetation::tree) struct CarpetStates {
    block: u32,
    ids: [[u32; 81]; 2],
}

#[derive(Clone, Copy)]
struct Carpet {
    base: bool,
    sides: [usize; 4],
}

impl CarpetStates {
    pub(in crate::terrain::ore::vegetation::tree) fn read(
        registry: &RegistrySnapshot,
    ) -> io::Result<Self> {
        let mut ids = [[0; 81]; 2];
        for (base, states) in ids.iter_mut().enumerate() {
            for (index, id) in states.iter_mut().enumerate() {
                let shape = Carpet::from_index(base != 0, index);
                let [north, east, south, west] =
                    shape.sides.map(|side| ["none", "low", "tall"][side]);
                *id = registry
                    .block_state_id(
                        CARPET,
                        &[
                            ("bottom", if shape.base { "true" } else { "false" }),
                            ("north", north),
                            ("east", east),
                            ("south", south),
                            ("west", west),
                        ],
                    )
                    .ok_or_else(|| invalid("missing pale moss carpet"))?;
            }
        }
        Ok(Self {
            block: block_id(registry, CARPET)?,
            ids,
        })
    }

    fn at(&self, grid: &Grid, pos: Pos) -> Option<Carpet> {
        if grid.state(pos).block != self.block {
            return None;
        }
        let id = grid.state_id(pos);
        self.ids.iter().enumerate().find_map(|(base, states)| {
            states
                .iter()
                .position(|&state| state == id)
                .map(|index| Carpet::from_index(base != 0, index))
        })
    }

    fn id(&self, shape: Carpet) -> u32 {
        let [north, east, south, west] = shape.sides;
        self.ids[usize::from(shape.base)][north + 3 * east + 9 * south + 27 * west]
    }

    fn updated(
        &self,
        tree: &Tree,
        grid: &Grid,
        [x, y, z]: Pos,
        mut state: Carpet,
        create_sides: bool,
    ) -> Carpet {
        let above = self.at(grid, [x, y + 1, z]).filter(|s| !s.base);
        let below = self.at(grid, [x, y - 1, z]);
        for (i, [dx, dz, face]) in SIDES.into_iter().enumerate() {
            let side = &mut state.sides[i];
            if !tree.supports_face(grid, [x + dx, y, z + dz], face as usize) {
                *side = 0;
                continue;
            }
            if state.base || create_sides {
                *side = 1;
            }
            if *side == 1 {
                if above.is_some_and(|s| s.sides[i] != 0) {
                    *side = 2;
                }
                if !state.base && below.is_some_and(|s| s.sides[i] == 0) {
                    *side = 0;
                }
            }
        }
        state
    }

    pub(in crate::terrain::ore::vegetation::tree) fn update(
        &self,
        tree: &Tree,
        grid: &mut Grid,
        pos @ [x, y, z]: Pos,
    ) {
        let Some(state) = self.at(grid, pos) else {
            return;
        };
        let below = [x, y - 1, z];
        let survives = if state.base {
            !grid.air(below)
        } else {
            self.at(grid, below).is_some_and(|s| s.base)
        };
        let updated = self.updated(tree, grid, pos, state, false);
        let id = if survives && (updated.base || updated.sides != [0; 4]) {
            self.id(updated)
        } else {
            0
        };
        if grid.state_id(pos) != id {
            grid.set(pos, id);
        }
    }

    fn place(&self, tree: &Tree, grid: &mut Grid, pos @ [x, y, z]: Pos) {
        let base = self.updated(tree, grid, pos, Carpet::from_index(true, 0), true);
        grid.set(pos, self.id(base));
        let above = [x, y + 1, z];
        let allowed = self.at(grid, above).map_or_else(
            || grid.state(above).plant.replaceable,
            |carpet| !carpet.base,
        );
        if !allowed {
            return;
        }
        let mut top = self.updated(tree, grid, above, Carpet::from_index(false, 0), true);
        for side in &mut top.sides {
            if *side != 0 && !region_bit(grid) {
                *side = 0;
            }
        }
        let id = self.id(top);
        if top.sides != [0; 4] && grid.state_id(above) != id {
            grid.set(above, id);
            grid.set(pos, self.id(self.updated(tree, grid, pos, base, true)));
        }
    }
}

impl Carpet {
    fn from_index(base: bool, mut index: usize) -> Self {
        let sides = std::array::from_fn(|_| {
            let side = index % 3;
            index /= 3;
            side
        });
        Self { base, sides }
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
