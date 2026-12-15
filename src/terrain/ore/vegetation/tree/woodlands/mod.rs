//! Vanilla woodland selectors. The outer placement chooses a column, then
//! the selected child applies its *own* filters, without retries on failure.
use super::*;
use crate::terrain::trees::Foliage;

mod compile;
mod decorate;
mod fallen;
mod grow;
mod mangrove;
mod moss;
pub(super) use moss::CarpetStates;
mod mushroom;
mod shelf;
use mushroom::Mushroom;
use shelf::Shelf;

pub(in crate::terrain::ore) struct Woodland {
    // All tree families use the same state tables and soil provider.
    tree: Arc<Tree>,
    sapling: bool,
    options: Selection,
}

enum Selection {
    PalePatch(Box<moss::PatchStates>),
    Ordered(Vec<Choice>),
    Weighted(Vec<(i32, Choice)>, i32),
    Island([Mushroom; 2]),
}

struct Choice {
    chance: Option<f32>,
    substrate: Substrate,
    kind: Kind,
}

enum Substrate {
    Any,
    Mangrove(Vec<u32>),
    Vegetation,
    Grove { snow: u32, powder: u32 },
}

enum Kind {
    Mushroom(Mushroom),
    Standing(Standing, [u32; 3]),
    Fallen(Fallen, [u32; 3]),
    Patch(Box<Patch>),
}

struct Standing {
    height: [i32; 3],
    shape: Shape,
    leaves: [u32; 2],
    decorators: Vec<Decorator>,
}

enum Shape {
    Single(Foliage),
    Mangrove(Box<mangrove::Mangrove>),
    DarkOak,
    Poplar,
    Giant { pine: bool },
    Bush,
    MegaJungle,
}

impl Shape {
    fn ignore_vines(&self) -> bool {
        matches!(
            self,
            Self::Single(_) | Self::DarkOak | Self::Poplar | Self::Mangrove(_)
        )
    }
}

enum Decorator {
    Propagule {
        probability: f32,
        states: [u32; 5],
    },
    Heart {
        probability: f32,
        state: u32,
    },
    PaleMoss(Box<moss::Moss>),
    Shelf(Shelf),
    TrunkVine,
    LeafVine(f32),
    Cocoa {
        probability: f32,
        states: [[u32; 3]; 4],
    },
    Podzol {
        replaceable: Vec<u32>,
        snow: [u32; 3],
        states: [u32; 2],
    },
    Bees {
        probability: f32,
        state: u32,
    },
    Ground {
        tries: i32,
        radius: Pos,
        provider: Provider,
    },
}

struct Fallen {
    length: [i32; 2],
    vines: bool,
    probability: f32,
    mushrooms: Provider,
    shelf: Option<Shelf>,
}

impl Woodland {
    pub(in crate::terrain::ore) fn place(
        &self,
        grid: &mut Grid,
        random: &mut Random,
        [x, y, z]: Pos,
    ) -> bool {
        let survives = |y| grid.state([x, y - 1, z]).plant.vegetation;
        if self.sapling && !survives(y) {
            return false;
        }
        let choice = match &self.options {
            Selection::PalePatch(patch) => return patch.place(&self.tree, grid, random, [x, y, z]),
            Selection::Weighted(options, total) => {
                let roll = random.next_bounded(*total);
                let Some((_, choice)) = options.iter().find(|(end, _)| roll < *end) else {
                    return false;
                };
                choice
            }
            Selection::Ordered(options) => {
                let Some(choice) = options
                    .iter()
                    .find(|o| o.chance.is_none_or(|p| random.next_float() < p))
                else {
                    return false;
                };
                choice
            }
            Selection::Island([red, brown]) => {
                let choice = if random.next_boolean() { red } else { brown };
                return choice.place(&self.tree, grid, random, [x, y, z]);
            }
        };
        choice.place(&self.tree, grid, random, [x, y, z])
    }
}

impl Choice {
    fn place(&self, tree: &Tree, grid: &mut Grid, random: &mut Random, [x, mut y, z]: Pos) -> bool {
        let survives = |y| grid.state([x, y - 1, z]).plant.vegetation;
        match self.substrate {
            Substrate::Any => (),
            Substrate::Mangrove(ref supported) => {
                if !supported.contains(&grid.state([x, y - 1, z]).block) {
                    return false;
                }
            }
            Substrate::Vegetation if !survives(y) => return false,
            Substrate::Vegetation => (),
            Substrate::Grove { snow, powder } => {
                let limit = y + 8;
                while grid.state([x, y, z]).block == powder {
                    if y == limit {
                        return false;
                    }
                    y += 1;
                }
                let below = grid.state([x, y - 1, z]).block;
                if below != snow && below != powder {
                    return false;
                }
            }
        }
        let origin = [x, y, z];
        match &self.kind {
            Kind::Mushroom(mushroom) => mushroom.place(tree, grid, random, origin),
            Kind::Patch(patch) => patch.place(grid, random, origin),
            Kind::Standing(grow, logs) => grow.place(tree, grid, random, origin, *logs),
            Kind::Fallen(fallen, logs) => {
                fallen.place(tree, grid, random, origin, *logs);
                true
            }
        }
    }
}

/// FeaturePoolElement carries one registry placement with no biome selector.
pub(in crate::terrain) struct CampFeature(Option<Choice>);

impl Grid<'_, '_> {
    pub(in crate::terrain) fn camp_feature(
        &mut self,
        feature: &CampFeature,
        random: &mut Random,
        origin: Pos,
    ) -> io::Result<Vec<(Pos, u32)>> {
        let decorator = self.decorator;
        let features = &decorator.features;
        if let Some(choice) = &feature.0 {
            let tree = features
                .iter()
                .find_map(|f| match &f.kind {
                    Feature::Tree(table) => Some(table),
                    _ => None,
                })
                .ok_or_else(|| invalid("missing camp tree state table"))?;
            self.village_writes = Some(Vec::new());
            choice.place(tree, self, random, origin);
        } else {
            let bamboo = features
                .iter()
                .find_map(|f| match &f.kind {
                    Feature::Stalk(s) if s.is_structure_bamboo() => Some(s),
                    _ => None,
                })
                .ok_or_else(|| invalid("missing camp bamboo"))?;
            self.village_writes = Some(Vec::new());
            bamboo.place(self, random, origin);
        }
        Ok(self.village_writes.take().unwrap())
    }
}

fn shuffle(positions: &mut [Pos], random: &mut Random) {
    for i in (1..positions.len()).rev() {
        positions.swap(i, random.next_bounded(i as i32 + 1) as usize);
    }
}
