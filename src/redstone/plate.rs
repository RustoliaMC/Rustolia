//! BasePressurePlateBlock and its binary and weighted implementations.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Plate {
    Wood,
    Stone,
    Light,
    Heavy,
}

impl Plate {
    pub(super) fn for_block(name: &str) -> Self {
        match name {
            "minecraft:stone_pressure_plate" | "minecraft:polished_blackstone_pressure_plate" => {
                Self::Stone
            }
            "minecraft:light_weighted_pressure_plate" => Self::Light,
            "minecraft:heavy_weighted_pressure_plate" => Self::Heavy,
            _ => Self::Wood,
        }
    }

    pub(crate) fn weighted(self) -> bool {
        matches!(self, Self::Light | Self::Heavy)
    }

    pub(super) fn delay(self) -> u8 {
        if self.weighted() { 10 } else { 20 }
    }

    pub(crate) fn current(self, state: &BlockState) -> u8 {
        if self.weighted() {
            number(state)
        } else {
            15 * u8::from(powered(state))
        }
    }

    pub(crate) fn strength(self, count: usize) -> u8 {
        let capacity = match self {
            Self::Light => 15,
            Self::Heavy => 150,
            _ => return 15 * u8::from(count > 0),
        };
        let fraction = count.min(capacity) as f32 / capacity as f32;
        (fraction * 15.).ceil() as u8
    }

    pub(super) fn updated(
        self,
        registry: &RegistrySnapshot,
        state: &BlockState,
        signal: i32,
    ) -> Option<u32> {
        Some(if self.weighted() {
            change(
                registry,
                state,
                "power",
                LEVELS.get(usize::try_from(signal).ok()?)?,
            )
        } else {
            change(registry, state, "powered", boolean(signal > 0))
        })
    }

    pub(super) fn sound(self, state: &BlockState) -> String {
        let material = match self {
            Self::Stone => "stone",
            Self::Heavy | Self::Light => "metal",
            Self::Wood => match state.name.as_str() {
                "minecraft:cherry_pressure_plate" => "cherry_wood",
                "minecraft:bamboo_pressure_plate" => "bamboo_wood",
                "minecraft:crimson_pressure_plate" | "minecraft:warped_pressure_plate" => {
                    "nether_wood"
                }
                _ => "wooden",
            },
        };
        let edge = if self.current(state) > 0 { "on" } else { "off" };
        format!("{material}_pressure_plate.click_{edge}")
    }
}
