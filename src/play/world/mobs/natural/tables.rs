//! BiomeDefaultFeatures, OverworldBiomes and NetherBiomes. CREATURE
//! shares its ordered entries with the original generation pass.
//! Keep unsupported entries in place. They consume a draw and a group
//! without transferring their weight to a supported mob.
use super::{Kind, RandomSource, population};
use Table::Fixed;

type Entry = (Option<Kind>, i32, i32, i32); // species, weight, min, max
type Animals = &'static [(&'static str, i32, i32, i32)];

#[derive(Clone, Copy)]
pub(super) enum Table {
    Fixed(&'static [Entry], &'static [Entry]),
    Animals(Animals),
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Group {
    pub(super) kind: Option<Kind>,
    min: i32,
    max: i32,
}

impl Table {
    fn entries(self) -> impl Iterator<Item = (Group, i32)> {
        let (first, last, animals): (&'static [Entry], &'static [Entry], Animals) = match self {
            Self::Fixed(a, b) => (a, b, &[]),
            Self::Animals(animals) => (&[], &[], animals),
        };
        let creatures = animals.iter().map(|&(id, weight, min, max)| {
            let kind = Kind::from_id(id).filter(|k| k.farm_animal() || *k == Kind::Parrot);
            (Group { kind, min, max }, weight)
        });
        first
            .iter()
            .chain(last)
            .map(|&(kind, weight, min, max)| (Group { kind, min, max }, weight))
            .chain(creatures)
    }

    pub(super) fn choose(self, random: &mut impl RandomSource) -> Option<(Group, i32)> {
        let total = self.entries().map(|(_, weight)| weight).sum::<i32>();
        if total == 0 {
            return None;
        }
        // WeightedList draws even for a singleton. ConstantInt does not.
        let mut pick = random.next_bounded(total);
        let (group, _) = self.entries().find(|&(_, weight)| {
            pick -= weight;
            pick < 0
        })?;
        let size = if group.min == group.max {
            group.min
        } else {
            random.next_int_inclusive(group.min, group.max)
        };
        Some((group, size))
    }

    // SpawnerData includes the count provider, independent of the weight.
    pub(super) fn contains(self, group: Group) -> bool {
        self.entries()
            .any(|(other, weight)| weight > 0 && other == group)
    }
}

pub(super) const HUT_CAT: Table = Fixed(&[(Some(Kind::Cat), 1, 1, 1)], &[]);
pub(super) const STRIDER: Table = Fixed(&[(Some(Kind::Strider), 60, 1, 2)], &[]);

pub(super) fn animals(biome: &str) -> Table {
    // Only spawnOriginalMobs uses the separate generation probability.
    Table::Animals(population::creatures(biome).1)
}

pub(super) fn water_creatures(category: super::Category, biome: &str) -> Table {
    use super::Category::*;
    const NAUTILUS: Entry = (Some(Kind::Nautilus), 5, 1, 1);
    const COLD_NAUTILUS: Entry = (Some(Kind::Nautilus), 2, 1, 1);
    const DOLPHIN: Entry = (Some(Kind::Dolphin), 2, 1, 2);
    match (category, biome.strip_prefix("minecraft:")) {
        (Axolotls, Some("lush_caves")) => Fixed(&[(Some(Kind::Axolotl), 10, 4, 6)], &[]),
        (UndergroundWaterCreature, Some(id)) if !matches!(id, "deep_dark" | "the_void") => {
            Fixed(&[(Some(Kind::GlowSquid), 10, 4, 6)], &[])
        }
        (WaterCreature, Some("river" | "frozen_river")) => {
            Fixed(&[(Some(Kind::Squid), 2, 1, 4)], &[])
        }
        (WaterCreature, Some("ocean" | "deep_ocean")) => Fixed(
            &[
                (Some(Kind::Squid), 1, 1, 4),
                (Some(Kind::Dolphin), 1, 1, 2),
                NAUTILUS,
            ],
            &[],
        ),
        (WaterCreature, Some("cold_ocean" | "deep_cold_ocean")) => {
            Fixed(&[(Some(Kind::Squid), 3, 1, 4), COLD_NAUTILUS], &[])
        }
        (WaterCreature, Some("frozen_ocean" | "deep_frozen_ocean")) => {
            Fixed(&[(Some(Kind::Squid), 1, 1, 4), COLD_NAUTILUS], &[])
        }
        (WaterCreature, Some("deep_lukewarm_ocean")) => {
            Fixed(&[(Some(Kind::Squid), 8, 1, 4), DOLPHIN, NAUTILUS], &[])
        }
        (WaterCreature, Some("lukewarm_ocean")) => {
            Fixed(&[(Some(Kind::Squid), 10, 1, 2), DOLPHIN, NAUTILUS], &[])
        }
        (WaterCreature, Some("warm_ocean")) => {
            Fixed(&[NAUTILUS, (Some(Kind::Squid), 10, 4, 4), DOLPHIN], &[])
        }
        _ => Fixed(&[], &[]),
    }
}

pub(super) fn ambient(biome: &str) -> Table {
    match biome {
        "minecraft:deep_dark" | "minecraft:the_void" => Fixed(&[], &[]),
        _ => Fixed(&[(Some(Kind::Bat), 10, 8, 8)], &[]),
    }
}

pub(super) fn water_ambient(biome: &str) -> Table {
    const TROPICAL: Entry = (Some(Kind::TropicalFish), 25, 8, 8);
    const PUFFER: Entry = (Some(Kind::Pufferfish), 5, 1, 3);
    const SALMON: Entry = (Some(Kind::Salmon), 15, 1, 5);
    match biome.strip_prefix("minecraft:") {
        Some("ocean" | "deep_ocean") => Fixed(&[(Some(Kind::Cod), 10, 3, 6)], &[]),
        Some("cold_ocean" | "deep_cold_ocean") => {
            Fixed(&[(Some(Kind::Cod), 15, 3, 6), SALMON], &[])
        }
        Some("frozen_ocean" | "deep_frozen_ocean") => Fixed(&[SALMON], &[]),
        Some("river" | "frozen_river") => Fixed(&[(Some(Kind::Salmon), 5, 1, 5)], &[]),
        Some("lukewarm_ocean") => Fixed(&[(Some(Kind::Cod), 15, 3, 6), PUFFER, TROPICAL], &[]),
        Some("deep_lukewarm_ocean") => Fixed(&[(Some(Kind::Cod), 8, 3, 6), PUFFER, TROPICAL], &[]),
        Some("warm_ocean") => Fixed(&[(Some(Kind::Pufferfish), 15, 1, 3), TROPICAL], &[]),
        Some("mangrove_swamp" | "lush_caves") => Fixed(&[TROPICAL], &[]),
        _ => Fixed(&[], &[]),
    }
}

pub(super) const END: Table = Fixed(&[(Some(Kind::Enderman), 10, 4, 4)], &[]);
pub(super) const MONUMENT: Table = Fixed(&[(Some(Kind::Guardian), 1, 2, 4)], &[]);
pub(super) const OUTPOST: Table = Fixed(&[(Some(Kind::Pillager), 1, 1, 1)], &[]);
pub(super) const HUT: Table = Fixed(&[(Some(Kind::Witch), 1, 1, 1)], &[]);
pub(super) const FORTRESS: Table = Fixed(
    &[
        (Some(Kind::Blaze), 10, 2, 3),
        (Some(Kind::ZombifiedPiglin), 5, 4, 4),
        (Some(Kind::WitherSkeleton), 8, 5, 5),
        (Some(Kind::Skeleton), 2, 5, 5),
        (Some(Kind::MagmaCube(1)), 3, 4, 4),
    ],
    &[],
);

pub(super) fn nether(biome: &str) -> Table {
    Fixed(
        match biome {
            "minecraft:nether_wastes" => &[
                (Some(Kind::Ghast), 50, 4, 4),
                (Some(Kind::ZombifiedPiglin), 100, 4, 4),
                (Some(Kind::MagmaCube(1)), 2, 4, 4),
                (Some(Kind::Enderman), 1, 4, 4),
                (Some(Kind::Piglin), 15, 4, 4),
            ],
            "minecraft:soul_sand_valley" => &[
                (Some(Kind::Skeleton), 20, 5, 5),
                (Some(Kind::Ghast), 50, 4, 4),
                (Some(Kind::Enderman), 1, 4, 4),
            ],
            "minecraft:basalt_deltas" => &[
                (Some(Kind::Ghast), 40, 1, 1),
                (Some(Kind::MagmaCube(1)), 100, 2, 5),
            ],
            "minecraft:crimson_forest" => &[
                (Some(Kind::ZombifiedPiglin), 1, 2, 4),
                (Some(Kind::Hoglin), 9, 3, 4),
                (Some(Kind::Piglin), 5, 3, 4),
            ],
            "minecraft:warped_forest" => &[(Some(Kind::Enderman), 1, 4, 4)],
            _ => &[],
        },
        &[],
    )
}

const fn monsters(zombie: i32, villager: i32, horse: i32, skeleton: i32) -> [Entry; 9] {
    [
        (Some(Kind::Spider), 100, 4, 4),
        (Some(Kind::Zombie), zombie, 4, 4),
        (Some(Kind::ZombieVillager), villager, 1, 1),
        (Some(Kind::ZombieHorse), horse, 1, 1),
        (Some(Kind::Skeleton), skeleton, 4, 4),
        (Some(Kind::Creeper), 100, 4, 4),
        (Some(Kind::Slime(1)), 100, 4, 4),
        (Some(Kind::Enderman), 10, 1, 4),
        (Some(Kind::Witch), 5, 1, 1),
    ]
}

const COMMON: [Entry; 9] = monsters(95, 5, 0, 100);
const WITH_HORSE: [Entry; 9] = monsters(90, 5, 5, 100);
const SWAMP: [Entry; 9] = monsters(95, 5, 0, 70);
const DESERT: [Entry; 9] = monsters(19, 1, 0, 50);
const SNOW: [Entry; 9] = monsters(90, 5, 5, 20);
const SPIKES: [Entry; 9] = monsters(95, 5, 0, 20);
const PINE: [Entry; 9] = monsters(100, 25, 0, 100);
const STRAY: Entry = (Some(Kind::Stray), 80, 4, 4);
const DROWNED: Entry = (Some(Kind::Drowned), 5, 1, 1);

pub(super) fn overworld(biome: &str) -> Table {
    match biome.strip_prefix("minecraft:") {
        None | Some("deep_dark" | "the_void" | "mushroom_fields") => Fixed(&[], &[]),
        Some("old_growth_pine_taiga") => Fixed(&PINE, &[]),
        Some(
            "plains" | "sunflower_plains" | "savanna" | "savanna_plateau" | "windswept_savanna",
        ) => Fixed(&WITH_HORSE, &[]),
        Some("swamp" | "mangrove_swamp") => Fixed(
            &SWAMP,
            &[
                (Some(Kind::Slime(1)), 1, 1, 1),
                (Some(Kind::Bogged), 30, 4, 4),
            ],
        ),
        Some("desert") => Fixed(
            &DESERT,
            &[
                (Some(Kind::Husk), 80, 4, 4),
                (Some(Kind::Parched), 50, 4, 4),
            ],
        ),
        Some("snowy_plains") => Fixed(&SNOW, &[STRAY]),
        Some("ice_spikes") => Fixed(&SPIKES, &[STRAY]),
        // Both jungles add ocelots to the MONSTER list explicitly.
        Some("jungle") => Fixed(&COMMON, &[(Some(Kind::Ocelot), 2, 1, 3)]),
        Some("bamboo_jungle") => Fixed(&COMMON, &[(Some(Kind::Ocelot), 2, 1, 1)]),
        Some("warm_ocean") => Fixed(&[DROWNED], &COMMON),
        Some(
            "ocean"
            | "deep_ocean"
            | "lukewarm_ocean"
            | "deep_lukewarm_ocean"
            | "cold_ocean"
            | "deep_cold_ocean"
            | "frozen_ocean"
            | "deep_frozen_ocean",
        ) => Fixed(&COMMON, &[DROWNED]),
        Some("river") => Fixed(&COMMON, &[(Some(Kind::Drowned), 100, 1, 1)]),
        Some("frozen_river") => Fixed(&COMMON, &[(Some(Kind::Drowned), 1, 1, 1)]),
        Some("dripstone_caves") => Fixed(&COMMON, &[(Some(Kind::Drowned), 95, 4, 4)]),
        Some("sulfur_caves") => Fixed(
            &[
                (Some(Kind::SulfurCube), 100, 2, 4), // Sulfur cube
                (Some(Kind::Creeper), 50, 2, 2),
                (Some(Kind::Skeleton), 50, 2, 2),
                (Some(Kind::Slime(1)), 25, 1, 1),
                (Some(Kind::CaveSpider), 20, 1, 1),
                (Some(Kind::Zombie), 50, 2, 2),
                (Some(Kind::Enderman), 10, 1, 1),
                (Some(Kind::Witch), 1, 1, 1),
                (Some(Kind::ZombieVillager), 5, 1, 1),
            ],
            &[],
        ),
        Some(_) => Fixed(&COMMON, &[]),
    }
}

#[test]
fn sulfur_caves_table_spawns_sulfur_cubes() {
    let Table::Fixed(first, last) = overworld("minecraft:sulfur_caves") else {
        panic!("sulfur_caves must use a fixed monster table");
    };
    assert!(last.is_empty());
    assert!(
        first
            .iter()
            .any(|&(kind, weight, min, max)| kind == Some(Kind::SulfurCube)
                && weight == 100
                && min == 2
                && max == 4),
        "sulfur_caves must include a sulfur cube group weighted 100 in 2..=4"
    );

    // Every draw must return SulfurCube in size 2..=4 with the group's weight.
    let mut rng = crate::random::XoroshiroRandomSource::new(0x5c6_5f3_c0);
    for _ in 0..64 {
        let group = Table::Fixed(
            &[(Some(Kind::SulfurCube), 100, 2, 4)],
            &[],
        );
        let Some((group, size)) = group.choose(&mut rng) else {
            panic!("expected a sulfur cube draw");
        };
        assert_eq!(group.kind, Some(Kind::SulfurCube));
        assert!((2..=4).contains(&size), "size {size} outside 2..=4");
    }
}
