super::super::identifiers! {
    LEATHER => "leather",
    COPPER => "copper",
    CHAINMAIL => "chainmail",
    IRON => "iron",
    GOLD => "gold",
    DIAMOND => "diamond",
    TURTLE_SCUTE => "turtle_scute",
    NETHERITE => "netherite",
    ARMADILLO_SCUTE => "armadillo_scute",
    ELYTRA => "elytra",
    SADDLE => "saddle",
    TRADER_LLAMA => "trader_llama",
    TRADER_LLAMA_BABY => "trader_llama_baby",
}

use super::super::{Identifier, vanilla_id};
use serde::{Deserialize, Serialize};

pub const ROOT_ID: &str = "minecraft:equipment_asset";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum DyeColor {
    White,
    Orange,
    Magenta,
    LightBlue,
    Yellow,
    Lime,
    Pink,
    Gray,
    LightGray,
    Cyan,
    Purple,
    Blue,
    Brown,
    Green,
    Red,
    Black,
}

impl DyeColor {
    pub fn name(self) -> &'static str {
        [
            "white",
            "orange",
            "magenta",
            "light_blue",
            "yellow",
            "lime",
            "pink",
            "gray",
            "light_gray",
            "cyan",
            "purple",
            "blue",
            "brown",
            "green",
            "red",
            "black",
        ][self as usize]
    }
    pub fn carpet(self) -> Identifier {
        vanilla_id(&format!("{}_carpet", self.name()))
    }
    pub fn harness(self) -> Identifier {
        vanilla_id(&format!("{}_harness", self.name()))
    }
}

impl DyeColor {
    pub const ALL: [Self; 16] = [
        Self::White,
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];

    pub fn texture_diffuse_color(self) -> u32 {
        [
            16383998, 16351261, 13061821, 3847130, 16701501, 8439583, 15961002, 4673362, 10329495,
            1481884, 8991416, 3949738, 8606770, 6192150, 11546150, 1908001,
        ][self as usize]
    }
}

/// Static equipment keys and the color-indexed carpet and harness keys.
pub fn contains(id: &Identifier) -> bool {
    IDS.contains(&id.as_str())
        || DyeColor::ALL
            .iter()
            .any(|color| color.carpet() == *id || color.harness() == *id)
}
