use super::text::TextColor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemRarity {
    Common,
    Uncommon,
    Rare,
    Epic,
}
impl ItemRarity {
    pub const fn color(self) -> TextColor {
        match self {
            Self::Common => TextColor::White,
            Self::Uncommon => TextColor::Yellow,
            Self::Rare => TextColor::Aqua,
            Self::Epic => TextColor::LightPurple,
        }
    }
}

pub mod tooltip {
    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    pub struct TooltipContext {
        pub advanced: bool,
        pub creative: bool,
    }
    impl TooltipContext {
        pub const fn new(advanced: bool, creative: bool) -> Self {
            Self { advanced, creative }
        }
        pub const fn as_advanced(self) -> Self {
            Self {
                advanced: true,
                ..self
            }
        }
        pub const fn as_creative(self) -> Self {
            Self {
                creative: true,
                ..self
            }
        }
    }
}
