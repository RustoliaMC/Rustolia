//! Registered materials used by interactive blocks and wood families.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PressurePlateSensitivity {
    Everything,
    Mobs,
}

/// Identifies the registered material sound set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockSoundType {
    Iron,
    Copper,
    Metal,
    Stone,
    Wood,
    CherryWood,
    NetherWood,
    BambooWood,
    HangingSign,
    CherryWoodHangingSign,
    NetherWoodHangingSign,
    BambooWoodHangingSign,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockSetType {
    pub name: &'static str,
    pub can_open_by_hand: bool,
    pub can_open_by_wind_charge: bool,
    pub can_button_be_activated_by_arrows: bool,
    pub pressure_plate_sensitivity: PressurePlateSensitivity,
    pub sound_type: BlockSoundType,
    pub door_close: &'static str,
    pub door_open: &'static str,
    pub trapdoor_close: &'static str,
    pub trapdoor_open: &'static str,
    pub pressure_plate_click_off: &'static str,
    pub pressure_plate_click_on: &'static str,
    pub button_click_off: &'static str,
    pub button_click_on: &'static str,
}

macro_rules! block_sounds {
    ($door:literal, $plate:literal, $button:literal) => {
        [
            concat!("minecraft:block.", $door, "_door.close"),
            concat!("minecraft:block.", $door, "_door.open"),
            concat!("minecraft:block.", $door, "_trapdoor.close"),
            concat!("minecraft:block.", $door, "_trapdoor.open"),
            concat!("minecraft:block.", $plate, "_pressure_plate.click_off"),
            concat!("minecraft:block.", $plate, "_pressure_plate.click_on"),
            concat!("minecraft:block.", $button, "_button.click_off"),
            concat!("minecraft:block.", $button, "_button.click_on"),
        ]
    };
}

impl BlockSetType {
    pub const IRON: Self = Self::material(
        "iron",
        false,
        false,
        false,
        PressurePlateSensitivity::Everything,
        BlockSoundType::Iron,
        block_sounds!("iron", "metal", "stone"),
    );
    pub const COPPER: Self = Self::material(
        "copper",
        true,
        true,
        false,
        PressurePlateSensitivity::Everything,
        BlockSoundType::Copper,
        block_sounds!("copper", "metal", "stone"),
    );
    pub const GOLD: Self = Self::material(
        "gold",
        false,
        true,
        false,
        PressurePlateSensitivity::Everything,
        BlockSoundType::Metal,
        block_sounds!("iron", "metal", "stone"),
    );
    pub const STONE: Self = Self::material(
        "stone",
        true,
        true,
        false,
        PressurePlateSensitivity::Mobs,
        BlockSoundType::Stone,
        block_sounds!("iron", "stone", "stone"),
    );
    pub const POLISHED_BLACKSTONE: Self = Self {
        name: "polished_blackstone",
        ..Self::STONE
    };
    pub const OAK: Self = Self::new("oak");
    pub const SPRUCE: Self = Self::new("spruce");
    pub const BIRCH: Self = Self::new("birch");
    pub const ACACIA: Self = Self::new("acacia");
    pub const CHERRY: Self = Self::wood(
        "cherry",
        BlockSoundType::CherryWood,
        block_sounds!("cherry_wood", "cherry_wood", "cherry_wood"),
    );
    pub const JUNGLE: Self = Self::new("jungle");
    pub const DARK_OAK: Self = Self::new("dark_oak");
    pub const PALE_OAK: Self = Self::new("pale_oak");
    pub const POPLAR: Self = Self::new("poplar");
    pub const CRIMSON: Self = Self::wood(
        "crimson",
        BlockSoundType::NetherWood,
        block_sounds!("nether_wood", "nether_wood", "nether_wood"),
    );
    pub const WARPED: Self = Self {
        name: "warped",
        ..Self::CRIMSON
    };
    pub const MANGROVE: Self = Self::new("mangrove");
    pub const BAMBOO: Self = Self::wood(
        "bamboo",
        BlockSoundType::BambooWood,
        block_sounds!("bamboo_wood", "bamboo_wood", "bamboo_wood"),
    );

    pub const VALUES: &'static [Self] = &[
        Self::IRON,
        Self::COPPER,
        Self::GOLD,
        Self::STONE,
        Self::POLISHED_BLACKSTONE,
        Self::OAK,
        Self::SPRUCE,
        Self::BIRCH,
        Self::ACACIA,
        Self::CHERRY,
        Self::JUNGLE,
        Self::DARK_OAK,
        Self::PALE_OAK,
        Self::POPLAR,
        Self::CRIMSON,
        Self::WARPED,
        Self::MANGROVE,
        Self::BAMBOO,
    ];

    pub const fn new(name: &'static str) -> Self {
        Self::wood(
            name,
            BlockSoundType::Wood,
            block_sounds!("wooden", "wooden", "wooden"),
        )
    }

    const fn wood(
        name: &'static str,
        sound_type: BlockSoundType,
        sounds: [&'static str; 8],
    ) -> Self {
        Self::material(
            name,
            true,
            true,
            true,
            PressurePlateSensitivity::Everything,
            sound_type,
            sounds,
        )
    }

    const fn material(
        name: &'static str,
        can_open_by_hand: bool,
        can_open_by_wind_charge: bool,
        can_button_be_activated_by_arrows: bool,
        pressure_plate_sensitivity: PressurePlateSensitivity,
        sound_type: BlockSoundType,
        sounds: [&'static str; 8],
    ) -> Self {
        let [
            door_close,
            door_open,
            trapdoor_close,
            trapdoor_open,
            pressure_plate_click_off,
            pressure_plate_click_on,
            button_click_off,
            button_click_on,
        ] = sounds;
        Self {
            name,
            can_open_by_hand,
            can_open_by_wind_charge,
            can_button_be_activated_by_arrows,
            pressure_plate_sensitivity,
            sound_type,
            door_close,
            door_open,
            trapdoor_close,
            trapdoor_open,
            pressure_plate_click_off,
            pressure_plate_click_on,
            button_click_off,
            button_click_on,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WoodType {
    pub name: &'static str,
    pub set_type: BlockSetType,
    pub sound_type: BlockSoundType,
    pub hanging_sign_sound_type: BlockSoundType,
    pub fence_gate_close: &'static str,
    pub fence_gate_open: &'static str,
}

impl WoodType {
    pub const OAK: Self = Self::new("oak", BlockSetType::OAK);
    pub const SPRUCE: Self = Self::new("spruce", BlockSetType::SPRUCE);
    pub const BIRCH: Self = Self::new("birch", BlockSetType::BIRCH);
    pub const ACACIA: Self = Self::new("acacia", BlockSetType::ACACIA);
    pub const CHERRY: Self = Self {
        sound_type: BlockSoundType::CherryWood,
        hanging_sign_sound_type: BlockSoundType::CherryWoodHangingSign,
        fence_gate_close: "minecraft:block.cherry_wood_fence_gate.close",
        fence_gate_open: "minecraft:block.cherry_wood_fence_gate.open",
        ..Self::new("cherry", BlockSetType::CHERRY)
    };
    pub const JUNGLE: Self = Self::new("jungle", BlockSetType::JUNGLE);
    pub const DARK_OAK: Self = Self::new("dark_oak", BlockSetType::DARK_OAK);
    pub const PALE_OAK: Self = Self::new("pale_oak", BlockSetType::PALE_OAK);
    pub const POPLAR: Self = Self::new("poplar", BlockSetType::POPLAR);
    pub const CRIMSON: Self = Self {
        sound_type: BlockSoundType::NetherWood,
        hanging_sign_sound_type: BlockSoundType::NetherWoodHangingSign,
        fence_gate_close: "minecraft:block.nether_wood_fence_gate.close",
        fence_gate_open: "minecraft:block.nether_wood_fence_gate.open",
        ..Self::new("crimson", BlockSetType::CRIMSON)
    };
    pub const WARPED: Self = Self {
        name: "warped",
        set_type: BlockSetType::WARPED,
        ..Self::CRIMSON
    };
    pub const MANGROVE: Self = Self::new("mangrove", BlockSetType::MANGROVE);
    pub const BAMBOO: Self = Self {
        sound_type: BlockSoundType::BambooWood,
        hanging_sign_sound_type: BlockSoundType::BambooWoodHangingSign,
        fence_gate_close: "minecraft:block.bamboo_wood_fence_gate.close",
        fence_gate_open: "minecraft:block.bamboo_wood_fence_gate.open",
        ..Self::new("bamboo", BlockSetType::BAMBOO)
    };

    pub const VALUES: &'static [Self] = &[
        Self::OAK,
        Self::SPRUCE,
        Self::BIRCH,
        Self::ACACIA,
        Self::CHERRY,
        Self::JUNGLE,
        Self::DARK_OAK,
        Self::PALE_OAK,
        Self::POPLAR,
        Self::CRIMSON,
        Self::WARPED,
        Self::MANGROVE,
        Self::BAMBOO,
    ];

    pub const fn new(name: &'static str, set_type: BlockSetType) -> Self {
        Self {
            name,
            set_type,
            sound_type: BlockSoundType::Wood,
            hanging_sign_sound_type: BlockSoundType::HangingSign,
            fence_gate_close: "minecraft:block.fence_gate.close",
            fence_gate_open: "minecraft:block.fence_gate.open",
        }
    }
}

macro_rules! name_codec {
    ($type:ident) => {
        impl $type {
            pub fn values() -> impl ExactSizeIterator<Item = Self> {
                Self::VALUES.iter().copied()
            }

            pub fn by_name(name: &str) -> Option<Self> {
                Self::values().find(|entry| entry.name == name)
            }
        }

        impl Serialize for $type {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.name)
            }
        }

        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let name = String::deserialize(deserializer)?;
                Self::by_name(&name).ok_or_else(|| {
                    serde::de::Error::custom(format_args!("unknown {} {name}", stringify!($type)))
                })
            }
        }
    };
}

name_codec!(BlockSetType);
name_codec!(WoodType);
