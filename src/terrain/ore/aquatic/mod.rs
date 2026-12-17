//! Vanilla aquatic decoration. The seagrass and sea-pickle pipelines
//! spread after choosing X/Z, then test each offset's own height and biome.
use super::*;
mod compile;
pub(super) use compile::NAMES;
mod coral;

pub const VANILLA_AQUATIC: &str = "target/registry/aquatic.bin";

type Pos = [i32; 3];

pub(super) struct Aquatic {
    water: u32,
    scatter: Option<i32>,
    plant: Plant,
}

enum Plant {
    Seagrass {
        tall_weight: i32,
        full_water: Vec<u32>,
        short: u32,
        lower: u32,
        upper: u32,
        excludes: Vec<u32>,
    },
    Pickles {
        states: [u32; 4],
        support: Vec<bool>,
    },
    Kelp {
        body: u32,
        tips: [u32; 4],
        excludes: Vec<u32>,
    },
    Coral(coral::Reef),
}

impl Aquatic {
    pub(super) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, _, z]: Pos,
        biomes: &[bool],
    ) -> bool {
        let mut placed = false;
        for _ in 0..self.scatter.unwrap_or(1) {
            // A symmetric zero-range TrapezoidInt still draws twice for Y.
            let [dx, _, dz] = if self.scatter.is_some() {
                [7, 0, 7].map(|r| random.next_bounded(r + 1) - random.next_bounded(r + 1))
            } else {
                [0; 3]
            };
            let (x, z) = (x + dx, z + dz);
            let y = if matches!(self.plant, Plant::Coral(_)) {
                grid.ocean_floor_wg(x, z)
            } else {
                grid.ocean_floor(x, z)
            };
            let pos = [x, y, z];
            if y > grid.decorator.min_y && biomes[grid.biome(pos)] {
                placed |= self.at(grid, random, pos);
            }
        }
        placed
    }

    fn at(&self, grid: &mut Grid, random: &mut Random, pos @ [x, y, z]: Pos) -> bool {
        // The coral selector runs before its child tests for water.
        if let Plant::Coral(reef) = &self.plant {
            return reef.place(grid, random, pos);
        }
        if grid.state(pos).block != self.water {
            return false;
        }
        let floor = [x, y - 1, z];
        let below = grid.state(floor);
        let above = [x, y + 1, z];
        match &self.plant {
            Plant::Seagrass {
                tall_weight,
                full_water,
                short,
                lower,
                upper,
                excludes,
            } => {
                let tall = random.next_bounded(100) < *tall_weight;
                if !below.plant.sturdy || excludes.contains(&below.block) {
                    return false;
                }
                if tall {
                    // TallSeagrassBlock requires a full fluid volume below.
                    // SimpleBlockFeature also requires the upper half to
                    // contain the exact source fluid of the new plant.
                    if !full_water.contains(&grid.state_id(pos))
                        || grid.state(above).block != self.water
                        || !grid.state(above).water
                    {
                        return false;
                    }
                    grid.set(pos, *lower);
                    grid.set(above, *upper);
                } else {
                    grid.set(pos, *short);
                }
            }
            Plant::Pickles { states, support } => {
                let id = states[random.next_bounded(4) as usize];
                if !support[grid.state_id(floor) as usize] {
                    return false;
                }
                grid.set(pos, id);
            }
            Plant::Kelp {
                body,
                tips,
                excludes,
            } => {
                if !below.plant.sturdy
                    || excludes.contains(&below.block)
                    || grid.state(above).block != self.water
                {
                    return false;
                }
                // BlockColumnFeature probes one cell ahead. Both the
                // probed block and its upper neighbor must still be water.
                let height = random.next_bounded(10) + 1;
                let actual = (0..height)
                    .find(|&i| grid.state([x, y + i + 2, z]).block != self.water)
                    .unwrap_or(height);
                // Prioritize the tip when truncating the lower layer.
                for i in 0..actual - 1 {
                    grid.set([x, y + i, z], *body);
                }
                if actual > 0 {
                    grid.set(
                        [x, y + actual - 1, z],
                        tips[random.next_bounded(4) as usize],
                    );
                }
                // An entirely truncated column still reports success.
            }
            Plant::Coral(_) => unreachable!(),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::ore::tests::{decorator, volume};

    // The test palette starts with air, a solid floor and water. ID 3
    // marks the tip or plant. No registry snapshot is needed.
    fn place(plant: Plant, depth: usize, source: bool) -> DecorationStats {
        let mut sample = decorator();
        sample.states[1].plant.sturdy = true;
        sample.states[2].motion = false;
        sample.states[2].water = source;
        sample.states.push(State {
            block: 3,
            motion: false,
            air: false,
            water: true,
            plant: Default::default(),
            solid_render: false,
            legacy_solid: false,
            motion_blocking: true,
        });
        let feature = &mut sample.features[0];
        feature.count = Count::Fixed(1);
        feature.placement = Placement::InSquare;
        feature.kind = Feature::Aquatic(Box::new(Aquatic {
            water: 2,
            scatter: None,
            plant,
        }));
        let mut base = volume();
        for column in base.cells.states.as_chunks_mut::<16>().0 {
            column[1..=depth].fill(2);
            column[depth + 1..].fill(0);
        }
        let mut grid = vec![base; 9];
        let mut chunks = grid
            .iter_mut()
            .map(CarvedVolume::as_decoration_chunk)
            .collect::<Vec<_>>();
        sample.decorate_grid(-1, -1, 3, &mut chunks).unwrap()
    }

    #[test]
    fn kelp_requires_two_water_cells_and_counts_a_fully_truncated_column() {
        let kelp = || Plant::Kelp {
            body: 3,
            tips: [3; 4],
            excludes: vec![],
        };
        assert_eq!(place(kelp(), 1, true).successful, 0);
        let shallow = place(kelp(), 2, true);
        assert_eq!((shallow.successful, shallow.blocks), (1, 0));
        let deeper = place(kelp(), 3, true);
        assert_eq!((deeper.successful, deeper.blocks), (1, 1));
        assert_eq!(deeper.random_draws, shallow.random_draws + 1);
    }

    #[test]
    fn tall_seagrass_needs_a_full_lower_and_a_source_upper_cell() {
        let grass = |full_water| Plant::Seagrass {
            tall_weight: 100,
            full_water,
            short: 3,
            lower: 3,
            upper: 3,
            excludes: vec![],
        };
        assert_eq!(place(grass(vec![]), 2, true).blocks, 0);
        assert_eq!(place(grass(vec![2]), 2, false).blocks, 0);
        assert_eq!(place(grass(vec![2]), 1, true).blocks, 0);
        assert_eq!(place(grass(vec![2]), 2, true).blocks, 2);
    }
}
