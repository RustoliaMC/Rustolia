//! FoxGroupData carries the founding coat and group size. Panda breeding
//! passes one randomly chosen allele from each parent, then mutates both.
use super::{Kind, Mob};
use crate::{player_data::Item, random::RandomSource};

#[derive(Clone, Debug, Default)]
pub(crate) struct Fox {
    pub snow: bool,
    pub trusted: [Option<[u8; 16]>; 2],
    pub flags: u8,
    pub since_food: i32,
    pub chew: u32,
    pub bush: Option<[i32; 3]>,
    pub bush_delay: i32,
    pub bush_ticks: i32,
    pub harvest: i32,
    pub rest: i32,
    pub stalk: i32,
}
impl Fox {
    pub fn trusts(&self, id: [u8; 16]) -> bool {
        self.trusted.contains(&Some(id))
    }
    pub fn sleeping(&self) -> bool {
        self.flags & 32 != 0
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Panda {
    pub genes: [u8; 2],
    pub flags: u8,
    pub unhappy: i32,
    pub sneeze: i32,
    pub eat: i32,
    pub roll: i32,
    pub roll_delta: [f64; 2],
    pub breeding_delay: i32,
    pub nearby_bamboo: bool,
}
impl Panda {
    pub const GENES: [&'static str; 7] = [
        "normal",
        "lazy",
        "worried",
        "playful",
        "brown",
        "weak",
        "aggressive",
    ];
    pub fn variant(&self) -> u8 {
        let [main, hidden] = self.genes;
        if matches!(main, 4 | 5) && main != hidden {
            0
        } else {
            main
        }
    }
    fn random_gene(random: &mut impl RandomSource) -> u8 {
        match random.next_bounded(16) {
            0 => 1,
            1 => 2,
            2 => 3,
            4 => 6,
            3 | 5..=8 => 5,
            9 | 10 => 4,
            _ => 0,
        }
    }
    pub fn inherit(&mut self, first: &Self, second: &Self, random: &mut impl RandomSource) {
        let parents = if random.next_boolean() {
            [first, second]
        } else {
            [second, first]
        };
        self.genes = parents.map(|parent| parent.genes[usize::from(!random.next_boolean())]);
        for gene in &mut self.genes {
            if random.next_bounded(32) == 0 {
                *gene = Self::random_gene(random)
            }
        }
    }
    pub fn blocked(&self) -> bool {
        self.flags != 0 || self.unhappy > 0
    }
}

impl Kind {
    pub(crate) fn wild_group(self) -> bool {
        matches!(
            self,
            Self::Rabbit
                | Self::Fox
                | Self::Panda
                | Self::Ocelot
                | Self::PolarBear
                | Self::Armadillo
                | Self::Goat
        )
    }
}

impl Mob {
    pub(crate) fn finalize_wild(
        &mut self,
        biome: &str,
        group: Option<u8>,
        random: &mut impl RandomSource,
    ) -> u8 {
        if self.kind == Kind::Rabbit {
            return self.finalize_rabbit(biome, group, random);
        }
        let next = if let Some(fox) = &mut self.fox {
            let size = group.unwrap_or_default() >> 1;
            fox.snow = group.map_or_else(
                || {
                    matches!(
                        biome.trim_start_matches("minecraft:"),
                        "snowy_plains"
                            | "ice_spikes"
                            | "frozen_ocean"
                            | "snowy_taiga"
                            | "frozen_river"
                            | "snowy_beach"
                            | "frozen_peaks"
                            | "jagged_peaks"
                            | "snowy_slopes"
                            | "grove"
                    )
                },
                |value| value & 1 != 0,
            );
            if size >= 2 {
                self.age = -24_000
            }
            if random.next_float() < 0.2 {
                let roll = random.next_float();
                let name = if roll < 0.05 {
                    "emerald"
                } else if roll < 0.2 {
                    "egg"
                } else if roll < 0.4 {
                    if random.next_boolean() {
                        "rabbit_foot"
                    } else {
                        "rabbit_hide"
                    }
                } else if roll < 0.6 {
                    "wheat"
                } else if roll < 0.8 {
                    "leather"
                } else {
                    "feather"
                };
                self.mouth = Some(Box::new(
                    Item::new(&format!("minecraft:{name}"), 1).expect("vanilla fox item"),
                ));
            }
            (size + 1).min(127) << 1 | u8::from(fox.snow)
        } else {
            if let Some(goat) = &mut self.goat {
                goat.initialize(random);
                goat.screaming = random.next_double() < 0.02;
                if self.age >= 0 && random.next_float() < 0.1 {
                    goat.horns[usize::from(!random.next_boolean())] = false;
                }
            }
            if matches!(self.kind, Kind::Goat | Kind::Armadillo)
                && group.is_some()
                && random.next_float() <= 0.05
            {
                self.age = -24_000;
            }
            if matches!(self.kind, Kind::Ocelot | Kind::PolarBear) && group.is_some() {
                // Both override AgeableMobGroupData with baby chance 1.0.
                random.next_float();
                self.age = -24_000;
            }
            if let Some(panda) = &mut self.panda {
                panda.genes = std::array::from_fn(|_| Panda::random_gene(random));
                if panda.variant() == 5 {
                    self.health = 10.
                }
                if group.is_some() && random.next_float() <= 0.2 {
                    self.age = -24_000
                }
            }
            0
        };
        random.triangle(0., 0.11485000000000001);
        self.gear.left = random.next_float() < 0.05;
        next
    }
}
