use super::super::{Key, RegistryKeySet, Result, TypedKey, check_registry, registries, types};
use super::{RegistryBuilder, nonnegative, validate};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttributeOperation {
    AddNumber,
    AddScalar,
    MultiplyScalarOne,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifier {
    pub key: Key,
    pub amount: f64,
    pub operation: AttributeOperation,
    pub slot: super::EquipmentSlotGroup,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeEntry {
    pub attribute: TypedKey<types::Attribute>,
    pub modifier: AttributeModifier,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContactDamage {
    pub damage_type: TypedKey<types::DamageType>,
    amount: f32,
    pub attribute_to_source: bool,
}

impl ContactDamage {
    pub fn of(
        damage_type: TypedKey<types::DamageType>,
        amount: f32,
        attribute_to_source: bool,
    ) -> Result<Self> {
        nonnegative(amount, "amount")?;
        Ok(Self {
            damage_type,
            amount,
            attribute_to_source,
        })
    }

    pub fn amount(&self) -> f32 {
        self.amount
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExplosionSettings {
    power: i32,
    pub incendiary: bool,
    fuse_ticks: i32,
}

impl ExplosionSettings {
    pub fn of(power: i32, incendiary: bool, fuse_ticks: i32) -> Result<Self> {
        validate(power >= 0, "power")?;
        validate(fuse_ticks > 0, "fuse_ticks")?;
        Ok(Self {
            power,
            incendiary,
            fuse_ticks,
        })
    }

    pub fn power(&self) -> i32 {
        self.power
    }

    pub fn fuse_ticks(&self) -> i32 {
        self.fuse_ticks
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnockbackModifiers {
    pub horizontal_power: f32,
    pub vertical_power: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundSettings {
    pub hit_sound: TypedKey<types::SoundEvent>,
    pub push_sound: TypedKey<types::SoundEvent>,
    pub push_sound_impulse_threshold: f32,
    pub push_sound_cooldown: f32,
}

entry!(SulfurCubeArchetypeRegistryEntry, SulfurCubeArchetypeBuilder {
    required {
        items: RegistryKeySet<types::ItemType> => set_items, |items: &RegistryKeySet<types::ItemType>, _| {
            check_registry(registries::ITEM.key(), items.registry_key().key())
        };
        knockback_modifiers: KnockbackModifiers => set_knockback_modifiers;
        sound_settings: SoundSettings => set_sound_settings, |settings: &SoundSettings, _| {
            check_registry(registries::SOUND_EVENT.key(), settings.hit_sound.registry_key().key())?;
            check_registry(registries::SOUND_EVENT.key(), settings.push_sound.registry_key().key())
        };
    }
    defaults {
        attribute_modifiers: Vec<AttributeEntry> = Vec::new() => set_attribute_modifiers,
            |entries: &Vec<AttributeEntry>, _| entries.iter().try_for_each(|entry| {
                check_registry(registries::ATTRIBUTE.key(), entry.attribute.registry_key().key())
            });
        buoyant: bool = false => set_buoyant;
        explosion: Option<ExplosionSettings> = None => set_explosion;
        contact_damage: Option<ContactDamage> = None => set_contact_damage,
            |value: &Option<ContactDamage>, _| value.as_ref().map_or(Ok(()), |damage| {
                check_registry(registries::DAMAGE_TYPE.key(), damage.damage_type.registry_key().key())
            });
    }
});
