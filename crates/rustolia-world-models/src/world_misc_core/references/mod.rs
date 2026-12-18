//! Typed built-in block and item references from the Canvas 26.3 registry declarations.

use std::borrow::Cow;

pub mod block_ids;
pub mod block_item_ids;
pub mod item_ids;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockId(pub Cow<'static, str>);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ItemId(pub Cow<'static, str>);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockItemId {
    pub block: BlockId,
    pub item: ItemId,
}
impl BlockItemId {
    pub const fn builtin(block: &'static str, item: &'static str) -> Self {
        Self {
            block: BlockId(Cow::Borrowed(block)),
            item: ItemId(Cow::Borrowed(item)),
        }
    }
    pub fn create(block: impl Into<Cow<'static, str>>, item: impl Into<Cow<'static, str>>) -> Self {
        Self {
            block: BlockId(with_namespace(block.into())),
            item: ItemId(with_namespace(item.into())),
        }
    }
    pub fn same(name: impl Into<Cow<'static, str>>) -> Self {
        let name = name.into();
        Self::create(name.clone(), name)
    }
}
fn with_namespace(id: Cow<'static, str>) -> Cow<'static, str> {
    if id.contains(':') {
        id
    } else {
        Cow::Owned(format!("minecraft:{id}"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorCollection<T>(pub [T; 16]);
impl<T> ColorCollection<T> {
    pub fn get(&self, color: DyeColor) -> &T {
        &self.0[color as usize]
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum WeatherState {
    Unaffected,
    Exposed,
    Weathered,
    Oxidized,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeatheringCopperCollection<T> {
    pub weathering: [T; 4],
    pub waxed: [T; 4],
}
impl<T> WeatheringCopperCollection<T> {
    pub fn get(&self, state: WeatherState, waxed: bool) -> &T {
        if waxed {
            &self.waxed[state as usize]
        } else {
            &self.weathering[state as usize]
        }
    }
}

macro_rules! block_id {
    ($path:expr) => {
        BlockId(std::borrow::Cow::Borrowed(concat!("minecraft:", $path)))
    };
}
macro_rules! item_id {
    ($path:expr) => {
        ItemId(std::borrow::Cow::Borrowed(concat!("minecraft:", $path)))
    };
}
macro_rules! block_item_id {
    ($path:expr) => {
        block_item_id!($path, $path)
    };
    ($block:expr, $item:expr) => {
        BlockItemId::builtin(concat!("minecraft:", $block), concat!("minecraft:", $item))
    };
}
macro_rules! colored {
    ($id:ident, $base:literal) => {
        ColorCollection([
            $id!(concat!("white_", $base)),
            $id!(concat!("orange_", $base)),
            $id!(concat!("magenta_", $base)),
            $id!(concat!("light_blue_", $base)),
            $id!(concat!("yellow_", $base)),
            $id!(concat!("lime_", $base)),
            $id!(concat!("pink_", $base)),
            $id!(concat!("gray_", $base)),
            $id!(concat!("light_gray_", $base)),
            $id!(concat!("cyan_", $base)),
            $id!(concat!("purple_", $base)),
            $id!(concat!("blue_", $base)),
            $id!(concat!("brown_", $base)),
            $id!(concat!("green_", $base)),
            $id!(concat!("red_", $base)),
            $id!(concat!("black_", $base)),
        ])
    };
}
macro_rules! copper {
    ($base:literal) => {
        copper!($base, $base)
    };
    ($unaffected:literal, $base:literal) => {
        WeatheringCopperCollection {
            weathering: [
                block_item_id!($unaffected),
                block_item_id!(concat!("exposed_", $base)),
                block_item_id!(concat!("weathered_", $base)),
                block_item_id!(concat!("oxidized_", $base)),
            ],
            waxed: [
                block_item_id!(concat!("waxed_", $unaffected)),
                block_item_id!(concat!("waxed_exposed_", $base)),
                block_item_id!(concat!("waxed_weathered_", $base)),
                block_item_id!(concat!("waxed_oxidized_", $base)),
            ],
        }
    };
}

pub(crate) use {block_id, block_item_id, colored, copper, item_id};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_registries_keep_aliases_and_collections() {
        assert_eq!(item_ids::MUSIC_DISC_13.0, "minecraft:music_disc_13");
        assert_eq!(
            block_item_ids::COPPER_BLOCK
                .get(WeatherState::Unaffected, true)
                .block
                .0,
            "minecraft:waxed_copper_block"
        );
        assert_eq!(
            block_item_ids::COPPER_BLOCK
                .get(WeatherState::Exposed, false)
                .block
                .0,
            "minecraft:exposed_copper"
        );
        assert_eq!(
            block_ids::WALL_BANNER.get(DyeColor::LightBlue).0,
            "minecraft:light_blue_wall_banner"
        );
    }
}
