//! MultifaceGrowthFeature, with the default MultifaceSpreader rules.
//! The initial surface whitelist does not restrict secondary growth.
use super::*;

const INITIAL: [usize; 5] = [1, 2, 5, 3, 4];

pub(in crate::terrain::ore) struct Lichen {
    tree: Arc<vegetation::Tree>,
    water: u32,
    block: u32,
    supports: Vec<u32>,
    faces: Vec<u8>,
    states: [u32; 128],
}

fn offset(mut pos: Pos, face: usize) -> Pos {
    pos[[1, 2, 0][face / 2]] += if face & 1 == 0 { -1 } else { 1 };
    pos
}

fn shuffle(directions: &mut [usize], random: &mut Random) {
    for i in (2..=directions.len()).rev() {
        directions.swap(i - 1, random.next_bounded(i as i32) as usize);
    }
}

impl Lichen {
    pub(super) fn read(
        def: &Value,
        registry: &RegistrySnapshot,
        tree: Arc<vegetation::Tree>,
    ) -> io::Result<Self> {
        if def["type"] != "minecraft:multiface_growth"
            || def["block"] != "minecraft:glow_lichen"
            || def["search_range"] != 20
            || def["can_place_on_floor"] == true
            || def["can_place_on_ceiling"] != true
            || def["can_place_on_wall"] != true
            || def["chance_of_spreading"].as_f64().unwrap_or(0.5) != 0.5
        {
            return Err(invalid("unsupported glow lichen growth"));
        }
        let supports = list(&def["can_be_placed_on"])?
            .iter()
            .map(|id| block_id(registry, text(id)?))
            .collect::<io::Result<Vec<_>>>()?;
        let mut faces = vec![0; registry.block_states().len()];
        let mut states = [u32::MAX; 128];
        for (i, block) in registry.block_states().iter().enumerate() {
            if block.name != "minecraft:glow_lichen" {
                continue;
            }
            let mut mask = 0u8;
            for (j, key) in [
                "down",
                "up",
                "north",
                "south",
                "west",
                "east",
                "waterlogged",
            ]
            .into_iter()
            .enumerate()
            {
                if block.pairs().any(|pair| pair == (key, "true")) {
                    mask |= 1 << j;
                }
            }
            states[mask as usize] = i as u32;
            faces[i] = mask & 63;
        }
        if states.contains(&u32::MAX) || supports.is_empty() {
            return Err(invalid("missing lichen states or substrates"));
        }
        Ok(Self {
            tree,
            supports,
            faces,
            states,
            water: block_id(registry, "minecraft:water")?,
            block: block_id(registry, "minecraft:glow_lichen")?,
        })
    }

    pub(super) fn place(&self, grid: &mut Grid, random: &mut Random, pos: Pos) -> bool {
        let state = grid.state(pos);
        if !(state.air || state.block == self.water) {
            return false;
        }
        let mut directions = INITIAL;
        shuffle(&mut directions, random);
        if self.grow(grid, random, pos, &directions) {
            return true;
        }
        for side in directions {
            let mut directions = INITIAL;
            let mut n = 0;
            for face in INITIAL {
                if face != side ^ 1 {
                    directions[n] = face;
                    n += 1;
                }
            }
            shuffle(&mut directions[..n], random);
            // In this pin each search step resets the mutable position
            // relative to the origin. Failed probes make no writes or rolls.
            let next = offset(pos, side);
            let cell = grid.state(next);
            if (cell.air || cell.block == self.water || cell.block == self.block)
                && self.grow(grid, random, next, &directions[..n])
            {
                return true;
            }
        }
        false
    }

    fn grow(&self, grid: &mut Grid, random: &mut Random, pos: Pos, directions: &[usize]) -> bool {
        for &face in directions {
            if !self.supports.contains(&grid.state(offset(pos, face)).block) {
                continue;
            }
            if !self.attach(grid, pos, face) {
                return false;
            }
            if random.next_float() < 0.5 {
                self.spread(grid, random, pos, face);
            }
            return true;
        }
        false
    }

    fn attach(&self, grid: &mut Grid, pos: Pos, face: usize) -> bool {
        let mask = self.faces[grid.state_id(pos) as usize];
        if mask & (1 << face) != 0
            || grid.index(pos).is_none()
            || !self.tree.supports_face(grid, offset(pos, face), face ^ 1)
        {
            return false;
        }
        let index = usize::from(mask | (1 << face)) | (usize::from(grid.state(pos).water) << 6);
        grid.set(pos, self.states[index]);
        grid.post_processing.push(pos);
        true
    }

    fn spread(&self, grid: &mut Grid, random: &mut Random, pos: Pos, from: usize) {
        let mut directions = [0, 1, 2, 3, 4, 5];
        shuffle(&mut directions, random);
        let mask = self.faces[grid.state_id(pos) as usize];
        for side in directions {
            if side / 2 == from / 2 || mask & (1 << side) != 0 {
                continue;
            }
            let next = offset(pos, side);
            for (target, face) in [(pos, side), (next, from), (offset(next, from), side ^ 1)] {
                let state = grid.state(target);
                if (state.air
                    || state.block == self.block
                    || state.block == self.water && state.water)
                    && self.attach(grid, target, face)
                {
                    return;
                }
            }
        }
    }
}
