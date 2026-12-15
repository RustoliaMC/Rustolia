//! Source water and block update contracts shared by the waterlogged blocks.

use super::BlockPos;
use super::decoration::{SignBlock, StainedGlassPaneBlock};
use super::geometry::{LightGeometry, SlabBlock, SlabType, StairBlock};
use super::interactive::{
    ChainBlock, CopperChestBlock, CopperGolemStatueBlock, HeavyCoreBlock, LanternBlock, LightBlock,
    LightningRodBlock, WeatheringCopperChainBlock, WeatheringLightningRodBlock,
};
use super::mechanics::ScaffoldingBlock;
use super::natural::AmethystClusterBlock;

pub const WATER_TICK_DELAY: u32 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WaterSource {
    pub falling: bool,
}

pub trait WaterloggedBlock: Sized {
    fn waterlogged(&self) -> bool;
    fn set_waterlogged(&mut self, value: bool);

    fn source(&self) -> Option<WaterSource> {
        self.waterlogged().then_some(WaterSource { falling: false })
    }

    fn schedule_water_update(&self, pos: BlockPos, schedule: impl FnOnce(BlockPos, u32)) {
        if self.waterlogged() {
            schedule(pos, WATER_TICK_DELAY);
        }
    }

    fn can_place_liquid(&self, is_water_source: bool, _creative_player: bool) -> bool {
        is_water_source
    }

    fn can_pick_up(&self, _creative_player: bool) -> bool {
        self.waterlogged()
    }

    /// Check both liquid acceptance and whether the state is already wet.
    fn place_liquid(mut self, is_water_source: bool, creative_player: bool) -> Option<Self> {
        if self.waterlogged() || !self.can_place_liquid(is_water_source, creative_player) {
            return None;
        }
        self.set_waterlogged(true);
        Some(self)
    }

    /// Return the state installed before the caller checks survival and drops it if necessary.
    fn pick_up(mut self, creative_player: bool) -> Option<Self> {
        if !self.can_pick_up(creative_player) {
            return None;
        }
        self.set_waterlogged(false);
        Some(self)
    }
}

macro_rules! waterlogged_field {
    ($($state:ty),+ $(,)?) => {$(
        impl WaterloggedBlock for $state {
            fn waterlogged(&self) -> bool { self.waterlogged }
            fn set_waterlogged(&mut self, value: bool) { self.waterlogged = value; }
        }
    )+};
}

waterlogged_field!(
    AmethystClusterBlock,
    ChainBlock,
    CopperChestBlock,
    CopperGolemStatueBlock,
    HeavyCoreBlock,
    LanternBlock,
    LightBlock,
    LightningRodBlock,
    ScaffoldingBlock,
    SignBlock,
    StainedGlassPaneBlock,
    StairBlock,
);

impl WaterloggedBlock for SlabBlock {
    fn waterlogged(&self) -> bool {
        self.waterlogged
    }
    fn set_waterlogged(&mut self, value: bool) {
        self.waterlogged = value;
    }
    fn can_place_liquid(&self, is_water_source: bool, _creative_player: bool) -> bool {
        self.slab_type != SlabType::Double && is_water_source
    }
}

impl WaterloggedBlock for LightGeometry {
    fn waterlogged(&self) -> bool {
        self.water_source().is_some()
    }
    fn set_waterlogged(&mut self, value: bool) {
        match self {
            Self::Barrier { waterlogged } | Self::WaterloggedTransparent { waterlogged } => {
                *waterlogged = value
            }
            _ => {}
        }
    }
    fn source(&self) -> Option<WaterSource> {
        self.water_source().map(|falling| WaterSource { falling })
    }
    fn can_place_liquid(&self, is_water_source: bool, creative_player: bool) -> bool {
        is_water_source
            && match self {
                Self::WaterloggedTransparent { .. } => true,
                Self::Barrier { .. } => creative_player,
                _ => false,
            }
    }
    fn can_pick_up(&self, creative_player: bool) -> bool {
        self.waterlogged() && self.allows_bucket(creative_player)
    }
}

impl WaterloggedBlock for WeatheringCopperChainBlock {
    fn waterlogged(&self) -> bool {
        self.chain.waterlogged
    }
    fn set_waterlogged(&mut self, value: bool) {
        self.chain.waterlogged = value;
    }
}

impl WaterloggedBlock for WeatheringLightningRodBlock {
    fn waterlogged(&self) -> bool {
        self.rod.waterlogged
    }
    fn set_waterlogged(&mut self, value: bool) {
        self.rod.waterlogged = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_water_sources_and_bucket_permissions() {
        let glass = LightGeometry::WaterloggedTransparent { waterlogged: false };
        assert!(glass.place_liquid(false, false).is_none());
        let glass = glass.place_liquid(true, false).unwrap();
        assert_eq!(glass.source(), Some(WaterSource { falling: true }));
        let barrier = LightGeometry::Barrier { waterlogged: true };
        assert_eq!(barrier.source(), Some(WaterSource { falling: false }));
        assert!(barrier.pick_up(false).is_none());
        assert_eq!(barrier.pick_up(true).unwrap().source(), None);
        let mut tick = None;
        barrier.schedule_water_update([4, 5, 6], |pos, delay| tick = Some((pos, delay)));
        assert_eq!(tick, Some(([4, 5, 6], 5)));
        let slab = SlabBlock {
            slab_type: SlabType::Double,
            waterlogged: false,
        };
        assert!(slab.place_liquid(true, true).is_none());
    }
}
