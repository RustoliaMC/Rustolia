//! Sulfur cube archetype data and built-in registrations.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchetypeItems {
    Tag(String),
    Items(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeOperation {
    AddValue,
    AddMultipliedTotal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttributeEntry {
    pub attribute: String,
    pub modifier_id: String,
    pub amount: f64,
    pub operation: AttributeOperation,
}

fn identifier_path(key: &str) -> &str {
    key.split_once(':').map_or(key, |(_, path)| path)
}

impl AttributeEntry {
    pub fn add(attribute: &str, amount: f64, archetype: &str) -> Self {
        Self {
            attribute: attribute.into(),
            modifier_id: format!(
                "minecraft:{}_add_{}",
                identifier_path(archetype),
                identifier_path(attribute)
            ),
            amount,
            operation: AttributeOperation::AddValue,
        }
    }
    pub fn multiply(attribute: &str, factor: f64, archetype: &str) -> Self {
        Self {
            attribute: attribute.into(),
            modifier_id: format!(
                "minecraft:{}_mul_{}",
                identifier_path(archetype),
                identifier_path(attribute)
            ),
            amount: factor - 1.0,
            operation: AttributeOperation::AddMultipliedTotal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExplosionData {
    pub power: u32,
    pub causes_fire: bool,
    pub fuse: std::num::NonZeroU32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContactDamage<A = f32> {
    pub damage_type: String,
    pub amount: A,
    pub attribute_to_source: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KnockbackModifiers {
    pub horizontal_power: f32,
    pub vertical_power: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SoundSettings<S = String> {
    pub hit_sound: S,
    pub push_sound: S,
    pub push_sound_impulse_threshold: f32,
    pub push_sound_cooldown: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SulfurCubeArchetype<A = f32> {
    pub items: ArchetypeItems,
    pub attribute_modifiers: Vec<AttributeEntry>,
    pub buoyant: bool,
    pub explosion: Option<ExplosionData>,
    pub contact_damage: Option<ContactDamage<A>>,
    pub knockback_modifiers: KnockbackModifiers,
    pub sound_settings: SoundSettings,
}

impl<A> SulfurCubeArchetype<A> {
    pub const DEFAULT_KNOCKBACK_MODIFIERS: KnockbackModifiers = KnockbackModifiers {
        horizontal_power: 0.33,
        vertical_power: 0.06,
    };
    pub const DEFAULT_SOUND_SETTINGS: SoundSettings<&'static str> = SoundSettings {
        hit_sound: "minecraft:entity.sulfur_cube.regular.hit",
        push_sound: "minecraft:entity.sulfur_cube.regular.push",
        push_sound_impulse_threshold: 0.2,
        push_sound_cooldown: 0.5,
    };
}

named_enum! {
    pub enum SulfurCubeArchetypes {
        Regular = 0 => "regular", Bouncy = 1 => "bouncy", SlowBouncy = 2 => "slow_bouncy",
        SlowFlat = 3 => "slow_flat", FastFlat = 4 => "fast_flat", Light = 5 => "light",
        FastSliding = 6 => "fast_sliding", SlowSliding = 7 => "slow_sliding", Sticky = 8 => "sticky",
        HighResistance = 9 => "high_resistance", Explosive = 10 => "explosive", Hot = 11 => "hot",
    }
}

struct BuiltinProperties {
    physics: [f32; 4],
    buoyant: bool,
    knockback: [f32; 2],
    sound: [f32; 2],
}

impl SulfurCubeArchetypes {
    pub fn key(self) -> String {
        format!("minecraft:{}", self.name())
    }

    pub fn by_key(key: &str) -> Option<Self> {
        Self::by_name(key.strip_prefix("minecraft:").unwrap_or(key))
    }

    pub fn bootstrap() -> impl Iterator<Item = (Self, SulfurCubeArchetype)> {
        Self::ALL.iter().copied().map(|id| (id, id.archetype()))
    }

    pub fn archetype(self) -> SulfurCubeArchetype {
        let data = self.properties();
        let [speed, bounce, friction, drag] = data.physics.map(f64::from);
        let key = self.name();
        let attribute_modifiers = vec![
            AttributeEntry::add("minecraft:knockback_resistance", -speed, key),
            AttributeEntry::add("minecraft:explosion_knockback_resistance", -speed, key),
            AttributeEntry::add("minecraft:bounciness", bounce, key),
            AttributeEntry::multiply("minecraft:friction_modifier", friction, key),
            AttributeEntry::multiply("minecraft:air_drag_modifier", drag, key),
        ];
        SulfurCubeArchetype {
            items: ArchetypeItems::Tag(format!("minecraft:sulfur_cube_archetype/{key}")),
            attribute_modifiers,
            buoyant: data.buoyant,
            explosion: if self == Self::Explosive {
                std::num::NonZeroU32::new(120).map(|fuse| ExplosionData {
                    power: 3,
                    causes_fire: false,
                    fuse,
                })
            } else {
                None
            },
            contact_damage: (self == Self::Hot).then(|| ContactDamage {
                damage_type: "minecraft:sulfur_cube_hot".into(),
                amount: 1.0,
                attribute_to_source: false,
            }),
            knockback_modifiers: KnockbackModifiers {
                horizontal_power: data.knockback[0],
                vertical_power: data.knockback[1],
            },
            sound_settings: SoundSettings {
                hit_sound: format!("minecraft:entity.sulfur_cube.{key}.hit"),
                push_sound: format!("minecraft:entity.sulfur_cube.{key}.push"),
                push_sound_impulse_threshold: data.sound[0],
                push_sound_cooldown: data.sound[1],
            },
        }
    }

    fn properties(self) -> BuiltinProperties {
        let (physics, buoyant, knockback, sound) = match self {
            Self::Regular => ([1.0, 0.5, 0.3, 0.1], true, [0.4125, 0.09], [0.2, 0.5]),
            Self::Bouncy => ([2.0, 0.9, 0.3, 0.01], true, [0.4125, 0.105], [0.3, 0.7]),
            Self::SlowBouncy => ([-0.4, 0.6, 0.3, 0.05], false, [0.4125, 0.24], [0.05, 0.5]),
            Self::SlowFlat => ([-0.5, 0.4, 0.4, 0.1], false, [0.4125, 0.105], [0.03, 0.9]),
            Self::FastFlat => ([1.0, 0.5, 0.2, 0.01], false, [0.9125, 0.09], [0.03, 0.9]),
            Self::Light => ([1.0, 1.0, 0.3, 1.8], true, [0.4125, 0.18], [0.2, 0.7]),
            Self::FastSliding => ([-0.5, 0.1, 0.05, 0.01], false, [0.6625, 0.09], [0.05, 1.0]),
            Self::SlowSliding => ([-0.8, 0.1, 0.05, 0.01], false, [0.4125, 0.09], [0.02, 1.0]),
            Self::Sticky => ([2.0, 0.0, 2.0, 0.01], false, [0.4125, 0.09], [0.05, 0.5]),
            Self::HighResistance => ([-0.7, 0.2, 1.0, 0.01], false, [0.4125, 0.09], [0.03, 0.7]),
            Self::Explosive => ([1.0, 0.5, 0.3, 0.3], true, [0.4125, 0.09], [0.1, 0.7]),
            Self::Hot => ([1.0, 0.5, 0.3, 0.1], true, [0.4125, 0.09], [0.2, 0.7]),
        };
        BuiltinProperties {
            physics,
            buoyant,
            knockback,
            sound,
        }
    }
}
