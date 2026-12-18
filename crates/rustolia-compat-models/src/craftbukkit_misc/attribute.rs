use super::{Holder, Key, Uuid};
use std::collections::BTreeMap;

pub fn uuid_to_key(uuid: Uuid) -> Key {
    let path = match uuid {
        0xc1c727718b8eba4a_ace081a93c8928b2 => "armor.body",
        0x7107de5e7ce84030_940e514c1f160890 => "effect.slowness",
        0x60b1b7dbfffd4ad0_817cd6c6a93d8a45 => "enchantment.aqua_affinity",
        0x49455a497ec545ba_b8863b90b23a1718 => "attacking",
        0x020e0dfb87ae4653_9556831010e291a0 => "attacking",
        0x55fced67e92a486e_9800b47f202c4386 => "effect.minining_fatigue",
        0xb9716dbd50df4080_850e70347d24e687 => "enchantment.soul_speed",
        0x92437d00c3a74f2e_8f6c1f21585d5dd0 => "enchantment.swift_sneak",
        0x5cd17e52a79a43d3_a52990fde04b181e => "drinking",
        0x736565d2e1a7403d_a3f81aeb3e302542 => "creative_mode_block_range",
        0x3ceb37c0db6246b5_bd02785457b01d96 => "enchantment.efficiency",
        0x5d6f0ba2118646ac_b896c61c5cee99cc => "effect.health_boost",
        0x7e0292f2943448d5_a29f9583af7df27f => "covered",
        0xeae29cf0701e4ed6_883a96f798f3dab5 => "effect.absorption",
        0x98491ef697b14584_ae8271a8cc85cf73 => "creative_mode_entity_range",
        0xcc5af1422bd24215_b6362605aed11727 => "effect.unluck",
        0xd8499b040e664726_ab2964469d734e0d => "armor.leggings",
        0x5d3d087bdebe4037_b53ed84f3ff51f17 => "enchantment.sweeping_edge",
        0x91aeaa56376b4498_935b2f7f68070635 => "effect.speed",
        0x87f46a96686f4796_b03522e16ee9e038 => "enchantment.soul_speed",
        0x07a65791f64d4e79_86c7f83932f007ec => "enchantment.respiration",
        0x9e36292401de4ddd_a2b2d0f7a405a174 => "suffocating",
        0x662a6b8dda3e4c1c_881396ea6097278d => "sprinting",
        0x9f3d476dc1184544_836564846904b48e => "armor.chestplate",
        0xb572ecd2ac0c4071_abde9594af072a37 => "enchantment.fire_protection",
        0x648d70646a604f59_8abec2c23a6dd7a9 => "effect.strength",
        0xfa233e1c41804865_b01bbcce9785aca3 => "base_attack_speed",
        0xc0105bf3aef846b0_9ebc92943757ccbe => "effect.jump_boost",
        0x03c3c89d70374b42_869fb146bcb64d2e => "effect.luck",
        0x1eaf83ff72074596_b37ad7a07b3ec4ce => "powder_snow",
        0x845db27cc624495f_8c9f6020a9a58b6b => "armor.boots",
        0xaf8b6e3f33284c0a_aa365ba2bb9dbef3 => "effect.haste",
        0x2ad3f246fee14e67_b88669fd380bb150 => "armor.helmet",
        0xb9766b5995664402_bc1f2ee2a276d836 => "baby",
        0x22653b89116e49dc_9b6b9971489b5be5 => "effect.weakness",
        0x40a9968f5c664e2f_b7f42ec2f4b3e450 => "enchantment.blast_protection",
        0x6555be7463b341f1_a24577833b3c2562 => "evil",
        0x766bfa6411f311ea_8d71362b9e155667 => "baby",
        0x11dc269a447646c0_aff39e17d7eb6801 => "enchantment.depth_strider",
        0xcb3f55d3645c4f38_a4979c13a33db5cf => "base_attack_damage",
        _ => return Key::new("minecraft", &super::profile::format_uuid(uuid)).expect("UUID key"),
    };
    Key::new("minecraft", path).expect("vanilla modifier key")
}

pub fn convert_if_needed(value: &str) -> Option<&str> {
    let value = match value {
        "Max Health" | "generic.maxHealth" => "generic.max_health",
        "Spawn Reinforcements Chance" | "zombie.spawnReinforcements" => {
            "zombie.spawn_reinforcements"
        }
        "Jump Strength" | "horse.jumpStrength" => "horse.jump_strength",
        "Follow Range" | "generic.followRange" => "generic.follow_range",
        "Knockback Resistance" | "generic.knockbackResistance" => "generic.knockback_resistance",
        "Movement Speed" | "generic.movementSpeed" => "generic.movement_speed",
        "Flying Speed" | "generic.flyingSpeed" => "generic.flying_speed",
        "generic.attackDamage" => "generic.attack_damage",
        "generic.attackKnockback" => "generic.attack_knockback",
        "generic.attackSpeed" => "generic.attack_speed",
        "generic.armorToughness" => "generic.armor_toughness",
        other => other,
    };
    (!value.contains(' ') && !value.chars().any(char::is_uppercase)).then_some(value)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sentiment {
    Positive,
    Neutral,
    Negative,
}

#[derive(Clone, Debug)]
pub struct Attribute {
    pub default_value: f64,
    pub translation_key: String,
    pub sentiment: Sentiment,
    pub range: Option<(f64, f64)>,
}

pub type CraftAttribute = Holder<Attribute>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    AddNumber,
    AddScalar,
    MultiplyScalarOne,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifier {
    pub key: Key,
    pub amount: f64,
    pub operation: Operation,
    pub persistent: bool,
}

#[derive(Clone, Debug)]
pub struct CraftAttributeInstance {
    pub attribute: CraftAttribute,
    pub base_value: f64,
    modifiers: BTreeMap<Key, AttributeModifier>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateModifier(pub Key);

impl CraftAttributeInstance {
    pub fn new(attribute: CraftAttribute) -> Self {
        Self {
            base_value: attribute.value.default_value,
            attribute,
            modifiers: BTreeMap::new(),
        }
    }
    pub fn add_modifier(&mut self, modifier: AttributeModifier) -> Result<(), DuplicateModifier> {
        use std::collections::btree_map::Entry;
        match self.modifiers.entry(modifier.key.clone()) {
            Entry::Occupied(entry) => Err(DuplicateModifier(entry.key().clone())),
            Entry::Vacant(entry) => {
                entry.insert(modifier);
                Ok(())
            }
        }
    }
    pub fn add_transient_modifier(
        &mut self,
        mut modifier: AttributeModifier,
    ) -> Result<(), DuplicateModifier> {
        modifier.persistent = false;
        self.add_modifier(modifier)
    }
    pub fn modifiers(&self) -> impl Iterator<Item = &AttributeModifier> {
        self.modifiers.values()
    }
    pub fn modifier(&self, key: &Key) -> Option<&AttributeModifier> {
        self.modifiers.get(key)
    }
    pub fn remove_modifier(&mut self, key: &Key) -> Option<AttributeModifier> {
        self.modifiers.remove(key)
    }
    pub fn modifier_by_uuid(&self, uuid: Uuid) -> Option<&AttributeModifier> {
        self.modifier(&uuid_to_key(uuid))
    }
    pub fn remove_by_uuid(&mut self, uuid: Uuid) -> Option<AttributeModifier> {
        self.remove_modifier(&uuid_to_key(uuid))
    }
    pub fn value(&self) -> f64 {
        let mut base = self.base_value;
        for modifier in self
            .modifiers()
            .filter(|m| m.operation == Operation::AddNumber)
        {
            base += modifier.amount;
        }
        let mut value = base;
        for modifier in self
            .modifiers()
            .filter(|m| m.operation == Operation::AddScalar)
        {
            value += base * modifier.amount;
        }
        for modifier in self
            .modifiers()
            .filter(|m| m.operation == Operation::MultiplyScalarOne)
        {
            value *= 1.0 + modifier.amount;
        }
        match self.attribute.value.range {
            Some((min, _)) if value.is_nan() => min,
            Some((min, max)) if min <= max => value.clamp(min, max),
            _ => value,
        }
    }
}

#[derive(Default)]
pub struct CraftAttributeMap(BTreeMap<Key, CraftAttributeInstance>);

impl CraftAttributeMap {
    pub fn register(&mut self, attribute: CraftAttribute) -> &mut CraftAttributeInstance {
        self.0
            .entry(attribute.key.clone())
            .or_insert_with(|| CraftAttributeInstance::new(attribute))
    }
    pub fn get(&self, key: &Key) -> Option<&CraftAttributeInstance> {
        self.0.get(key)
    }
    pub fn get_mut(&mut self, key: &Key) -> Option<&mut CraftAttributeInstance> {
        self.0.get_mut(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn applies_operations_in_order_and_rejects_duplicate_key() {
        let mut map = CraftAttributeMap::default();
        let attack = map.register(Holder {
            key: "attack_damage".parse().unwrap(),
            value: Attribute {
                default_value: 2.0,
                translation_key: "attribute.name.attack_damage".into(),
                sentiment: Sentiment::Positive,
                range: Some((0.0, 11.0)),
            }
            .into(),
        });
        for (key, amount, operation) in [
            ("a", 2.0, Operation::AddNumber),
            ("b", 0.5, Operation::AddScalar),
            ("c", 1.0, Operation::MultiplyScalarOne),
        ] {
            let modifier = AttributeModifier {
                key: key.parse().unwrap(),
                amount,
                operation,
                persistent: true,
            };
            assert!(attack.add_modifier(modifier.clone()).is_ok());
            assert!(attack.add_modifier(modifier).is_err());
        }
        assert_eq!(attack.value(), 11.0);
        assert_eq!(convert_if_needed("Max Health"), Some("generic.max_health"));
        assert_eq!(
            uuid_to_key(0).as_str(),
            "minecraft:00000000-0000-0000-0000-000000000000"
        );
    }
}
