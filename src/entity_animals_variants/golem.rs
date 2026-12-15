//! Shared golem defaults and copper golem weathering assets.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbstractGolem;

impl AbstractGolem {
    pub const AMBIENT_SOUND_INTERVAL: u32 = 120;

    pub const fn ambient_sound(self) -> Option<&'static str> {
        None
    }
    pub const fn hurt_sound(self) -> Option<&'static str> {
        None
    }
    pub const fn death_sound(self) -> Option<&'static str> {
        None
    }
    pub const fn remove_when_far_away(self, _distance_squared: f64) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum WeatherState {
    #[default]
    Unaffected,
    Exposed,
    Weathered,
    Oxidized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopperGolemOxidationLevel {
    pub spin_head_sound: &'static str,
    pub hurt_sound: &'static str,
    pub death_sound: &'static str,
    pub step_sound: &'static str,
    pub texture: &'static str,
    pub eye_texture: &'static str,
}

macro_rules! level {
    ($texture_suffix:literal, $sound_suffix:literal) => {
        CopperGolemOxidationLevel {
            spin_head_sound: concat!("minecraft:entity.copper_golem", $sound_suffix, ".spin"),
            hurt_sound: concat!("minecraft:entity.copper_golem", $sound_suffix, ".hurt"),
            death_sound: concat!("minecraft:entity.copper_golem", $sound_suffix, ".death"),
            step_sound: concat!("minecraft:entity.copper_golem", $sound_suffix, ".step"),
            texture: concat!(
                "minecraft:textures/entity/copper_golem/copper_golem",
                $texture_suffix,
                ".png"
            ),
            eye_texture: concat!(
                "minecraft:textures/entity/copper_golem/copper_golem_eyes",
                $texture_suffix,
                ".png"
            ),
        }
    };
}

pub struct CopperGolemOxidationLevels;

impl CopperGolemOxidationLevels {
    pub const UNAFFECTED: CopperGolemOxidationLevel = level!("", "");
    pub const EXPOSED: CopperGolemOxidationLevel = level!("_exposed", "");
    pub const WEATHERED: CopperGolemOxidationLevel = level!("_weathered", "_weathered");
    pub const OXIDIZED: CopperGolemOxidationLevel = level!("_oxidized", "_oxidized");

    pub const fn get(state: WeatherState) -> CopperGolemOxidationLevel {
        match state {
            WeatherState::Unaffected => Self::UNAFFECTED,
            WeatherState::Exposed => Self::EXPOSED,
            WeatherState::Weathered => Self::WEATHERED,
            WeatherState::Oxidized => Self::OXIDIZED,
        }
    }
}
