//! TamableAnimal owner and order are persistent. The pose is driven by
//! SitWhenOrderedToGoal, and may differ from the order (e.g. in water).
use crate::player_data::Item;
use crate::random::RandomSource;

#[derive(Clone, Debug)]
pub(crate) struct Wolf {
    pub owner: Option<[u8; 16]>,
    pub sitting: bool,
    pub seated: bool,
    pub angry_at: Option<[u8; 16]>,
    pub anger_end: i64,
    pub collar: u8,
    pub variant: &'static str,
    pub sound: &'static str,
    pub interested: bool,
    pub tame_sequence: u32,
    pub smoke_sequence: u32,
    pub armor: Option<Item>,
    pub armor_drop: bool,
    pub absorbed: bool,
    pub armor_cracked: bool,
    pub broken_sequence: u32,
    pub sit_goal: Option<bool>,
    pub following: bool,
    pub follow_delay: u8,
    pub begging: Option<(i32, u8)>,
    pub teleport: Option<[f64; 3]>,
    pub teleports: u32,
    pub owner_combat_seen: [Option<(i32, i64)>; 2],
    pub assisted_player: Option<i32>,
}

impl Default for Wolf {
    fn default() -> Self {
        Self {
            owner: None,
            sitting: false,
            seated: false,
            angry_at: None,
            anger_end: -1,
            collar: 14,
            variant: "minecraft:pale",
            sound: "minecraft:classic",
            interested: false,
            tame_sequence: 0,
            smoke_sequence: 0,
            armor: None,
            armor_drop: false,
            absorbed: false,
            armor_cracked: false,
            broken_sequence: 0,
            sit_goal: None,
            following: false,
            follow_delay: 0,
            begging: None,
            teleport: None,
            teleports: 0,
            owner_combat_seen: [None; 2],
            assisted_player: None,
        }
    }
}

impl super::Kind {
    pub(crate) fn turtle_sand(floor: &crate::nbt::NbtString) -> bool {
        *floor == "minecraft:sand"
            || *floor == "minecraft:red_sand"
            || *floor == "minecraft:suspicious_sand"
    }

    pub(crate) fn animal_floor(self, floor: &crate::nbt::NbtString) -> bool {
        if self == Self::Goat {
            return matches!(
                floor.to_string_lossy().as_ref(),
                "minecraft:grass_block"
                    | "minecraft:stone"
                    | "minecraft:snow"
                    | "minecraft:snow_block"
                    | "minecraft:packed_ice"
                    | "minecraft:gravel"
            );
        }
        if self == Self::Armadillo {
            return matches!(
                floor.to_string_lossy().as_ref(),
                "minecraft:grass_block"
                    | "minecraft:red_sand"
                    | "minecraft:coarse_dirt"
                    | "minecraft:terracotta"
                    | "minecraft:white_terracotta"
                    | "minecraft:yellow_terracotta"
                    | "minecraft:orange_terracotta"
                    | "minecraft:red_terracotta"
                    | "minecraft:brown_terracotta"
                    | "minecraft:light_gray_terracotta"
            );
        }
        if self == Self::Rabbit {
            return [
                "minecraft:grass_block",
                "minecraft:snow",
                "minecraft:snow_block",
                "minecraft:sand",
            ]
            .iter()
            .any(|name| *floor == *name);
        }
        if self == Self::Parrot {
            let id = floor.to_string_lossy();
            return matches!(id.as_ref(), "minecraft:grass_block" | "minecraft:air")
                || [
                    "_leaves",
                    "_log",
                    "_wood",
                    "_hyphae",
                    "warped_stem",
                    "crimson_stem",
                ]
                .iter()
                .any(|suffix| id.ends_with(suffix));
        }
        if self == Self::Turtle {
            return Self::turtle_sand(floor);
        }
        *floor == "minecraft:grass_block"
            || self == Self::Frog
                && (*floor == "minecraft:mud"
                    || *floor == "minecraft:mangrove_roots"
                    || *floor == "minecraft:muddy_mangrove_roots")
            || matches!(self, Self::Wolf | Self::Fox)
                && [
                    "minecraft:snow",
                    "minecraft:snow_block",
                    "minecraft:coarse_dirt",
                    "minecraft:podzol",
                ]
                .iter()
                .any(|name| *floor == *name)
    }
}

impl Wolf {
    pub const COATS: [&'static str; 9] = [
        "minecraft:pale",
        "minecraft:ashen",
        "minecraft:black",
        "minecraft:chestnut",
        "minecraft:rusty",
        "minecraft:snowy",
        "minecraft:spotted",
        "minecraft:striped",
        "minecraft:woods",
    ];
    // Sound variants are dynamic registry entries in resource path order.
    pub const SOUNDS: [&'static str; 7] = [
        "minecraft:angry",
        "minecraft:big",
        "minecraft:classic",
        "minecraft:cute",
        "minecraft:grumpy",
        "minecraft:puglin",
        "minecraft:sad",
    ];

    pub(crate) fn random_sound(random: &mut impl RandomSource) -> &'static str {
        Self::SOUNDS[random.next_bounded(Self::SOUNDS.len() as i32) as usize]
    }

    // WolfPackData(false) suppresses the usual AgeableMob baby roll. Only
    // the first pack member's biome chooses the coat; voices vary per wolf.
    pub(crate) fn finalize(
        &mut self,
        random: &mut impl RandomSource,
        biome: &str,
        pack: Option<u8>,
    ) -> u8 {
        if pack.is_none() {
            // PriorityProvider.pick draws even for a single winning entry.
            random.next_bounded(1);
        }
        let coat = pack.unwrap_or(match biome.strip_prefix("minecraft:").unwrap_or(biome) {
            "snowy_taiga" => 1,
            "old_growth_pine_taiga" => 2,
            "old_growth_spruce_taiga" => 3,
            "jungle" | "bamboo_jungle" | "sparse_jungle" => 4,
            "grove" => 5,
            "savanna" | "savanna_plateau" | "windswept_savanna" => 6,
            "badlands" | "wooded_badlands" | "eroded_badlands" => 7,
            "forest" => 8,
            _ => 0,
        });
        self.variant = Self::COATS[usize::from(coat)];
        self.sound = Self::random_sound(random);
        coat
    }
}
