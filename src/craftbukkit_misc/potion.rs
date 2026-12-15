#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobEffectCategory {
    Beneficial,
    Harmful,
    Neutral,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CraftPotionEffectTypeCategory {
    Beneficial,
    Harmful,
    Neutral,
}

impl From<MobEffectCategory> for CraftPotionEffectTypeCategory {
    fn from(category: MobEffectCategory) -> Self {
        match category {
            MobEffectCategory::Beneficial => Self::Beneficial,
            MobEffectCategory::Harmful => Self::Harmful,
            MobEffectCategory::Neutral => Self::Neutral,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_each_category() {
        for (native, api) in [
            (
                MobEffectCategory::Beneficial,
                CraftPotionEffectTypeCategory::Beneficial,
            ),
            (
                MobEffectCategory::Harmful,
                CraftPotionEffectTypeCategory::Harmful,
            ),
            (
                MobEffectCategory::Neutral,
                CraftPotionEffectTypeCategory::Neutral,
            ),
        ] {
            assert_eq!(CraftPotionEffectTypeCategory::from(native), api);
        }
    }
}
