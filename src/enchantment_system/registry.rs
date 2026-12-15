use super::{Enchantment, codec};
use crate::components::ComponentValueCodec;
use serde_json::Value;
use std::io;

#[derive(Clone, Debug, Default)]
pub struct EnchantmentRegistry(Vec<(String, Enchantment)>);

impl EnchantmentRegistry {
    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let mut registry = Self::default();
        for (id, value) in codec::object(value)? {
            registry.register(id, Enchantment::from_json(value, codecs)?)?;
        }
        Ok(registry)
    }

    pub fn register(&mut self, id: &str, enchantment: Enchantment) -> io::Result<()> {
        let id = codec::identifier(id)?;
        if self.get(&id).is_some() {
            return Err(codec::invalid(format!("duplicate enchantment {id}")));
        }
        self.0.push((id, enchantment));
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Enchantment> {
        let id = codec::identifier(id).ok()?;
        self.0
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Enchantment)> {
        self.0.iter().map(|(id, value)| (id.as_str(), value))
    }
}

pub struct Enchantments;

impl Enchantments {
    pub const PROTECTION: &'static str = "minecraft:protection";
    pub const FIRE_PROTECTION: &'static str = "minecraft:fire_protection";
    pub const FEATHER_FALLING: &'static str = "minecraft:feather_falling";
    pub const BLAST_PROTECTION: &'static str = "minecraft:blast_protection";
    pub const PROJECTILE_PROTECTION: &'static str = "minecraft:projectile_protection";
    pub const RESPIRATION: &'static str = "minecraft:respiration";
    pub const AQUA_AFFINITY: &'static str = "minecraft:aqua_affinity";
    pub const THORNS: &'static str = "minecraft:thorns";
    pub const DEPTH_STRIDER: &'static str = "minecraft:depth_strider";
    pub const FROST_WALKER: &'static str = "minecraft:frost_walker";
    pub const BINDING_CURSE: &'static str = "minecraft:binding_curse";
    pub const SOUL_SPEED: &'static str = "minecraft:soul_speed";
    pub const SWIFT_SNEAK: &'static str = "minecraft:swift_sneak";
    pub const SHARPNESS: &'static str = "minecraft:sharpness";
    pub const SMITE: &'static str = "minecraft:smite";
    pub const BANE_OF_ARTHROPODS: &'static str = "minecraft:bane_of_arthropods";
    pub const KNOCKBACK: &'static str = "minecraft:knockback";
    pub const FIRE_ASPECT: &'static str = "minecraft:fire_aspect";
    pub const LOOTING: &'static str = "minecraft:looting";
    pub const SWEEPING_EDGE: &'static str = "minecraft:sweeping_edge";
    pub const EFFICIENCY: &'static str = "minecraft:efficiency";
    pub const SILK_TOUCH: &'static str = "minecraft:silk_touch";
    pub const UNBREAKING: &'static str = "minecraft:unbreaking";
    pub const FORTUNE: &'static str = "minecraft:fortune";
    pub const POWER: &'static str = "minecraft:power";
    pub const PUNCH: &'static str = "minecraft:punch";
    pub const FLAME: &'static str = "minecraft:flame";
    pub const INFINITY: &'static str = "minecraft:infinity";
    pub const LUCK_OF_THE_SEA: &'static str = "minecraft:luck_of_the_sea";
    pub const LURE: &'static str = "minecraft:lure";
    pub const LOYALTY: &'static str = "minecraft:loyalty";
    pub const IMPALING: &'static str = "minecraft:impaling";
    pub const RIPTIDE: &'static str = "minecraft:riptide";
    pub const CHANNELING: &'static str = "minecraft:channeling";
    pub const MULTISHOT: &'static str = "minecraft:multishot";
    pub const QUICK_CHARGE: &'static str = "minecraft:quick_charge";
    pub const PIERCING: &'static str = "minecraft:piercing";
    pub const DENSITY: &'static str = "minecraft:density";
    pub const BREACH: &'static str = "minecraft:breach";
    pub const WIND_BURST: &'static str = "minecraft:wind_burst";
    pub const LUNGE: &'static str = "minecraft:lunge";
    pub const MENDING: &'static str = "minecraft:mending";
    pub const VANISHING_CURSE: &'static str = "minecraft:vanishing_curse";

    pub const KEYS: &'static [&'static str] = &[
        Self::PROTECTION,
        Self::FIRE_PROTECTION,
        Self::FEATHER_FALLING,
        Self::BLAST_PROTECTION,
        Self::PROJECTILE_PROTECTION,
        Self::RESPIRATION,
        Self::AQUA_AFFINITY,
        Self::THORNS,
        Self::DEPTH_STRIDER,
        Self::FROST_WALKER,
        Self::BINDING_CURSE,
        Self::SOUL_SPEED,
        Self::SWIFT_SNEAK,
        Self::SHARPNESS,
        Self::SMITE,
        Self::BANE_OF_ARTHROPODS,
        Self::KNOCKBACK,
        Self::FIRE_ASPECT,
        Self::LOOTING,
        Self::SWEEPING_EDGE,
        Self::EFFICIENCY,
        Self::SILK_TOUCH,
        Self::UNBREAKING,
        Self::FORTUNE,
        Self::POWER,
        Self::PUNCH,
        Self::FLAME,
        Self::INFINITY,
        Self::LUCK_OF_THE_SEA,
        Self::LURE,
        Self::LOYALTY,
        Self::IMPALING,
        Self::RIPTIDE,
        Self::CHANNELING,
        Self::MULTISHOT,
        Self::QUICK_CHARGE,
        Self::PIERCING,
        Self::DENSITY,
        Self::BREACH,
        Self::WIND_BURST,
        Self::LUNGE,
        Self::MENDING,
        Self::VANISHING_CURSE,
    ];

    pub fn bootstrap(codecs: &impl ComponentValueCodec) -> io::Result<EnchantmentRegistry> {
        let json = serde_json::from_str(include_str!("vanilla/enchantments.json"))
            .map_err(codec::invalid)?;
        EnchantmentRegistry::from_json(&json, codecs)
    }
}
