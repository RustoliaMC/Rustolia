use super::super::{BlockState, ItemStack, Key, Uuid};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleDataType {
    Void,
    Block,
    Item,
    Dust,
    DustTransition,
    Vibration,
    Float,
    Integer,
    Color,
    Trail,
    Spell,
    Geyser,
    GeyserBase,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VibrationDestination {
    Block([i32; 3]),
    Entity { id: Uuid, eye_height: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParticleData {
    Block(BlockState),
    LegacyBlock {
        material: Key,
        data: u8,
    },
    Item(ItemStack),
    Dust {
        rgb: u32,
        size: f32,
    },
    DustTransition {
        from_rgb: u32,
        to_rgb: u32,
        size: f32,
    },
    Vibration {
        destination: VibrationDestination,
        arrival_ticks: i32,
    },
    Float(f32),
    Integer(i32),
    Color(u32),
    Trail {
        target: [f64; 3],
        rgb: u32,
        duration: i32,
    },
    Spell {
        argb: u32,
        power: f32,
    },
    Geyser {
        water_blocks: i32,
    },
    GeyserBase {
        water_blocks: i32,
        burst_impulse: f32,
    },
}

impl ParticleData {
    pub fn kind(&self) -> ParticleDataType {
        match self {
            Self::Block(_) | Self::LegacyBlock { .. } => ParticleDataType::Block,
            Self::Item(_) => ParticleDataType::Item,
            Self::Dust { .. } => ParticleDataType::Dust,
            Self::DustTransition { .. } => ParticleDataType::DustTransition,
            Self::Vibration { .. } => ParticleDataType::Vibration,
            Self::Float(_) => ParticleDataType::Float,
            Self::Integer(_) => ParticleDataType::Integer,
            Self::Color(_) => ParticleDataType::Color,
            Self::Trail { .. } => ParticleDataType::Trail,
            Self::Spell { .. } => ParticleDataType::Spell,
            Self::Geyser { .. } => ParticleDataType::Geyser,
            Self::GeyserBase { .. } => ParticleDataType::GeyserBase,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftParticle {
    pub key: Key,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParticleOptions {
    pub particle: Key,
    pub data: Option<ParticleData>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleError {
    Missing(ParticleDataType),
    WrongType {
        expected: ParticleDataType,
        actual: ParticleDataType,
    },
    UnknownLegacyBlock,
}

impl CraftParticle {
    /// Construct from a particle present in the host registry.
    pub fn data_type(&self) -> ParticleDataType {
        use ParticleDataType::*;
        match self.key.parts() {
            (
                "minecraft",
                "block" | "falling_dust" | "block_marker" | "dust_pillar" | "block_crumble",
            ) => Block,
            ("minecraft", "item") => Item,
            ("minecraft", "dust") => Dust,
            ("minecraft", "dust_color_transition") => DustTransition,
            ("minecraft", "vibration") => Vibration,
            ("minecraft", "sculk_charge" | "dragon_breath") => Float,
            ("minecraft", "shriek") => Integer,
            ("minecraft", "entity_effect" | "tinted_leaves" | "flash") => Color,
            ("minecraft", "trail") => Trail,
            ("minecraft", "effect" | "instant_effect") => Spell,
            ("minecraft", "geyser" | "geyser_plume") => Geyser,
            ("minecraft", "geyser_base" | "geyser_poof") => GeyserBase,
            _ => Void,
        }
    }
    pub fn create_options(
        &self,
        data: Option<ParticleData>,
        legacy: impl FnOnce(&Key, u8) -> Option<BlockState>,
    ) -> Result<ParticleOptions, ParticleError> {
        let mut data = match data {
            Some(ParticleData::LegacyBlock { material, data }) => Some(ParticleData::Block(
                legacy(&material, data).ok_or(ParticleError::UnknownLegacyBlock)?,
            )),
            other => other,
        };
        let expected = self.data_type();
        match &data {
            None if expected != ParticleDataType::Void => {
                return Err(ParticleError::Missing(expected));
            }
            Some(value) if value.kind() != expected => {
                return Err(ParticleError::WrongType {
                    expected,
                    actual: value.kind(),
                });
            }
            _ => {}
        }
        match &mut data {
            Some(ParticleData::Dust { rgb, size }) => {
                *rgb &= 0x00ff_ffff;
                *size = size.clamp(0.01, 4.0);
            }
            Some(ParticleData::DustTransition {
                from_rgb,
                to_rgb,
                size,
            }) => {
                *from_rgb &= 0x00ff_ffff;
                *to_rgb &= 0x00ff_ffff;
                *size = size.clamp(0.01, 4.0);
            }
            Some(ParticleData::Trail { rgb, .. }) => *rgb &= 0x00ff_ffff,
            _ => {}
        }
        Ok(ParticleOptions {
            particle: self.key.clone(),
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_required_data_and_uses_full_registry_key() {
        let particle = |key: &str| CraftParticle {
            key: key.parse().unwrap(),
        };
        let no_legacy = |_: &Key, _| None;
        assert_eq!(
            particle("geyser_poof").create_options(None, no_legacy),
            Err(ParticleError::Missing(ParticleDataType::GeyserBase))
        );
        assert!(matches!(
            particle("flame").create_options(Some(ParticleData::Integer(1)), no_legacy),
            Err(ParticleError::WrongType {
                expected: ParticleDataType::Void,
                ..
            })
        ));
        assert!(
            particle("custom:geyser")
                .create_options(None, no_legacy)
                .is_ok()
        );
        let legacy = ParticleData::LegacyBlock {
            material: "stone".parse().unwrap(),
            data: 5,
        };
        let converted = particle("block_marker")
            .create_options(Some(legacy), |material, data| {
                Some(BlockState {
                    material: material.clone(),
                    properties: Default::default(),
                    legacy_data: data,
                })
            })
            .unwrap();
        assert!(matches!(
            converted.data,
            Some(ParticleData::Block(BlockState { legacy_data: 5, .. }))
        ));
    }
}
