macro_rules! named_enum {
    ($(#[$metadata:meta])* $name:ident { $($variant:ident = $id:literal => $key:literal),+ $(,)? }) => {
        $(#[$metadata])*
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        #[repr(u8)]
        pub enum $name { $($variant = $id),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub const fn id(self) -> u8 { self as u8 }

            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $key),+ }
            }

            pub fn by_id(id: i32) -> Self {
                usize::try_from(id).ok().and_then(|id| Self::ALL.get(id)).copied().unwrap_or(Self::ALL[0])
            }

            pub fn by_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.name() == name)
            }
        }
    };
}

named_enum!(DyeColor {
    White = 0 => "white", Orange = 1 => "orange", Magenta = 2 => "magenta",
    LightBlue = 3 => "light_blue", Yellow = 4 => "yellow", Lime = 5 => "lime",
    Pink = 6 => "pink", Gray = 7 => "gray", LightGray = 8 => "light_gray",
    Cyan = 9 => "cyan", Purple = 10 => "purple", Blue = 11 => "blue",
    Brown = 12 => "brown", Green = 13 => "green", Red = 14 => "red", Black = 15 => "black",
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DyePalette {
    pub diffuse_rgb: u32,
    pub firework_rgb: u32,
    pub text_rgb: u32,
    pub map_color_id: u8,
    pub terracotta_map_color_id: u8,
}

const DYE_PALETTES: [DyePalette; 16] = [
    DyePalette {
        diffuse_rgb: 16383998,
        firework_rgb: 15790320,
        text_rgb: 16777215,
        map_color_id: 8,
        terracotta_map_color_id: 36,
    },
    DyePalette {
        diffuse_rgb: 16351261,
        firework_rgb: 15435844,
        text_rgb: 16738335,
        map_color_id: 15,
        terracotta_map_color_id: 37,
    },
    DyePalette {
        diffuse_rgb: 13061821,
        firework_rgb: 12801229,
        text_rgb: 16711935,
        map_color_id: 16,
        terracotta_map_color_id: 38,
    },
    DyePalette {
        diffuse_rgb: 3847130,
        firework_rgb: 6719955,
        text_rgb: 10141901,
        map_color_id: 17,
        terracotta_map_color_id: 39,
    },
    DyePalette {
        diffuse_rgb: 16701501,
        firework_rgb: 14602026,
        text_rgb: 16776960,
        map_color_id: 18,
        terracotta_map_color_id: 40,
    },
    DyePalette {
        diffuse_rgb: 8439583,
        firework_rgb: 4312372,
        text_rgb: 12582656,
        map_color_id: 19,
        terracotta_map_color_id: 41,
    },
    DyePalette {
        diffuse_rgb: 15961002,
        firework_rgb: 14188952,
        text_rgb: 16738740,
        map_color_id: 20,
        terracotta_map_color_id: 42,
    },
    DyePalette {
        diffuse_rgb: 4673362,
        firework_rgb: 4408131,
        text_rgb: 8421504,
        map_color_id: 21,
        terracotta_map_color_id: 43,
    },
    DyePalette {
        diffuse_rgb: 10329495,
        firework_rgb: 11250603,
        text_rgb: 13882323,
        map_color_id: 22,
        terracotta_map_color_id: 44,
    },
    DyePalette {
        diffuse_rgb: 1481884,
        firework_rgb: 2651799,
        text_rgb: 65535,
        map_color_id: 23,
        terracotta_map_color_id: 45,
    },
    DyePalette {
        diffuse_rgb: 8991416,
        firework_rgb: 8073150,
        text_rgb: 10494192,
        map_color_id: 24,
        terracotta_map_color_id: 46,
    },
    DyePalette {
        diffuse_rgb: 3949738,
        firework_rgb: 2437522,
        text_rgb: 255,
        map_color_id: 25,
        terracotta_map_color_id: 47,
    },
    DyePalette {
        diffuse_rgb: 8606770,
        firework_rgb: 5320730,
        text_rgb: 9127187,
        map_color_id: 26,
        terracotta_map_color_id: 48,
    },
    DyePalette {
        diffuse_rgb: 6192150,
        firework_rgb: 3887386,
        text_rgb: 65280,
        map_color_id: 27,
        terracotta_map_color_id: 49,
    },
    DyePalette {
        diffuse_rgb: 11546150,
        firework_rgb: 11743532,
        text_rgb: 16711680,
        map_color_id: 28,
        terracotta_map_color_id: 50,
    },
    DyePalette {
        diffuse_rgb: 1908001,
        firework_rgb: 1973019,
        text_rgb: 0,
        map_color_id: 29,
        terracotta_map_color_id: 51,
    },
];

impl DyeColor {
    pub const fn palette(self) -> DyePalette {
        DYE_PALETTES[self as usize]
    }

    pub const fn texture_diffuse_color(self) -> u32 {
        self.palette().diffuse_rgb | 0xff00_0000
    }

    pub const fn text_color(self) -> u32 {
        self.palette().text_rgb | 0xff00_0000
    }

    pub fn by_firework_color(rgb: u32) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|dye| dye.palette().firework_rgb == rgb)
    }
    pub fn mix(
        self,
        other: Self,
        recipe: impl FnOnce(Self, Self) -> Option<Self>,
        random_bool: impl FnOnce() -> bool,
    ) -> Self {
        recipe(self, other).unwrap_or_else(|| if random_bool() { self } else { other })
    }
}

named_enum!(ItemDisplayContext {
    None = 0 => "none", ThirdPersonLeftHand = 1 => "thirdperson_lefthand",
    ThirdPersonRightHand = 2 => "thirdperson_righthand", FirstPersonLeftHand = 3 => "firstperson_lefthand",
    FirstPersonRightHand = 4 => "firstperson_righthand", Head = 5 => "head",
    Gui = 6 => "gui", Ground = 7 => "ground", Fixed = 8 => "fixed", OnShelf = 9 => "on_shelf",
});

impl ItemDisplayContext {
    pub const fn first_person(self) -> bool {
        matches!(self, Self::FirstPersonLeftHand | Self::FirstPersonRightHand)
    }

    pub const fn left_hand(self) -> bool {
        matches!(self, Self::FirstPersonLeftHand | Self::ThirdPersonLeftHand)
    }
}

named_enum!(Rarity {
    Common = 0 => "common", Uncommon = 1 => "uncommon", Rare = 2 => "rare", Epic = 3 => "epic",
});

impl Rarity {
    pub const fn color(self) -> &'static str {
        match self {
            Self::Common => "white",
            Self::Uncommon => "yellow",
            Self::Rare => "aqua",
            Self::Epic => "light_purple",
        }
    }
}

named_enum!(SwingAnimationType {
    None = 0 => "none", Whack = 1 => "whack", Stab = 2 => "stab",
});

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TooltipFlag {
    pub advanced: bool,
    pub creative: bool,
}

impl TooltipFlag {
    pub const NORMAL: Self = Self {
        advanced: false,
        creative: false,
    };
    pub const ADVANCED: Self = Self {
        advanced: true,
        creative: false,
    };

    pub const fn as_creative(self) -> Self {
        Self {
            creative: true,
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instrument {
    pub sound_event: String,
    pub use_duration: f32,
    pub range: f32,
    pub durability_damage: u32,
    pub description: String,
}

impl Instrument {
    pub fn new(
        sound_event: String,
        use_duration: f32,
        range: f32,
        durability_damage: u32,
        description: String,
    ) -> Option<Self> {
        (use_duration.is_finite() && use_duration >= 0.0 && range.is_finite() && range > 0.0)
            .then_some(Self {
                sound_event,
                use_duration,
                range,
                durability_damage,
                description,
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolMaterial {
    pub incorrect_blocks_for_drops: &'static str,
    pub durability: u16,
    pub speed: f32,
    pub attack_damage_bonus: f32,
    pub enchantment_value: u8,
    pub repair_items: &'static str,
}

macro_rules! material {
    ($name:literal, $durability:literal, $speed:literal, $damage:literal, $enchant:literal) => {
        Self {
            incorrect_blocks_for_drops: concat!("minecraft:incorrect_for_", $name, "_tool"),
            durability: $durability,
            speed: $speed,
            attack_damage_bonus: $damage,
            enchantment_value: $enchant,
            repair_items: concat!("minecraft:", $name, "_tool_materials"),
        }
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolRule {
    pub block: &'static str,
    pub is_tag: bool,
    pub speed: Option<f32>,
    pub correct_for_drops: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolProperties {
    pub material: ToolMaterial,
    pub rules: Vec<ToolRule>,
    pub default_speed: f32,
    pub damage_per_block: u8,
    pub can_destroy_in_creative: bool,
    pub attack_damage: f32,
    pub attack_speed: f32,
    pub damage_per_attack: u8,
    pub disable_blocking_seconds: f32,
}

impl ToolMaterial {
    pub const WOOD: Self = material!("wooden", 59, 2.0, 0.0, 15);
    pub const STONE: Self = material!("stone", 131, 4.0, 1.0, 5);
    pub const COPPER: Self = material!("copper", 190, 5.0, 1.0, 13);
    pub const IRON: Self = material!("iron", 250, 6.0, 2.0, 14);
    pub const DIAMOND: Self = material!("diamond", 1561, 8.0, 3.0, 10);
    pub const GOLD: Self = material!("gold", 32, 12.0, 0.0, 22);
    pub const NETHERITE: Self = material!("netherite", 2031, 9.0, 4.0, 15);

    pub fn tool(
        self,
        mines_efficiently: &'static str,
        attack_damage: f32,
        attack_speed: f32,
        disable_blocking_seconds: f32,
    ) -> ToolProperties {
        ToolProperties {
            material: self,
            rules: vec![
                ToolRule {
                    block: self.incorrect_blocks_for_drops,
                    is_tag: true,
                    speed: None,
                    correct_for_drops: Some(false),
                },
                ToolRule {
                    block: mines_efficiently,
                    is_tag: true,
                    speed: Some(self.speed),
                    correct_for_drops: Some(true),
                },
            ],
            default_speed: 1.0,
            damage_per_block: 1,
            can_destroy_in_creative: true,
            attack_damage: attack_damage + self.attack_damage_bonus,
            attack_speed,
            damage_per_attack: 2,
            disable_blocking_seconds,
        }
    }

    pub fn sword(self, attack_damage: f32, attack_speed: f32) -> ToolProperties {
        ToolProperties {
            material: self,
            rules: vec![
                ToolRule {
                    block: "minecraft:cobweb",
                    is_tag: false,
                    speed: Some(15.0),
                    correct_for_drops: Some(true),
                },
                ToolRule {
                    block: "minecraft:sword_instantly_mines",
                    is_tag: true,
                    speed: Some(f32::MAX),
                    correct_for_drops: None,
                },
                ToolRule {
                    block: "minecraft:sword_efficient",
                    is_tag: true,
                    speed: Some(1.5),
                    correct_for_drops: None,
                },
            ],
            default_speed: 1.0,
            damage_per_block: 2,
            can_destroy_in_creative: false,
            attack_damage: attack_damage + self.attack_damage_bonus,
            attack_speed,
            damage_per_attack: 1,
            disable_blocking_seconds: 0.0,
        }
    }
}

impl ToolProperties {
    pub fn speed_for(&self, mut matches: impl FnMut(&ToolRule) -> bool) -> f32 {
        self.rules
            .iter()
            .find_map(|rule| rule.speed.filter(|_| matches(rule)))
            .unwrap_or(self.default_speed)
    }

    pub fn correct_for_drops(&self, mut matches: impl FnMut(&ToolRule) -> bool) -> bool {
        self.rules
            .iter()
            .find_map(|rule| rule.correct_for_drops.filter(|_| matches(rule)))
            .unwrap_or(false)
    }
}
