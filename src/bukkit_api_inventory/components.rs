//! Item meta component snapshots and their validation.
use super::{EquipmentSlot, InventoryError, InventoryResult, Key, Material};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomModelDataComponent {
    pub floats: Vec<f32>,
    pub flags: Vec<bool>,
    pub strings: Vec<String>,
    pub colors: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoodComponent {
    nutrition: i32,
    pub saturation: f32,
    pub can_always_eat: bool,
}

impl FoodComponent {
    pub fn nutrition(&self) -> i32 {
        self.nutrition
    }
    pub fn set_nutrition(&mut self, nutrition: i32) -> InventoryResult<()> {
        if nutrition < 0 {
            return Err(InventoryError::InvalidValue("nutrition"));
        }
        self.nutrition = nutrition;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UseCooldownComponent {
    seconds: f32,
    pub group: Option<Key>,
}

impl Default for UseCooldownComponent {
    fn default() -> Self {
        Self {
            seconds: 1.0,
            group: None,
        }
    }
}

impl UseCooldownComponent {
    pub fn seconds(&self) -> f32 {
        self.seconds
    }
    pub fn set_seconds(&mut self, seconds: f32) -> InventoryResult<()> {
        if !seconds.is_finite() || seconds <= 0.0 {
            return Err(InventoryError::InvalidValue("cooldown"));
        }
        self.seconds = seconds;
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JukeboxPlayableComponent {
    pub song_key: Key,
}

impl Default for JukeboxPlayableComponent {
    fn default() -> Self {
        Self {
            song_key: Key::minecraft("13"),
        }
    }
}

impl JukeboxPlayableComponent {
    pub fn song<T>(&self, lookup: impl FnOnce(&Key) -> Option<T>) -> Option<T> {
        lookup(&self.song_key)
    }
    pub const fn show_in_tooltip(&self) -> bool {
        true
    }
    pub fn set_show_in_tooltip(&mut self, _show: bool) {}
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegistrySet<T> {
    Entries(Vec<T>),
    Tag(Key),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolRule {
    blocks: RegistrySet<Material>,
    pub speed: Option<f32>,
    pub correct_for_drops: Option<bool>,
}

impl ToolRule {
    pub fn new(
        blocks: RegistrySet<Material>,
        speed: Option<f32>,
        correct_for_drops: Option<bool>,
    ) -> InventoryResult<Self> {
        let mut rule = Self {
            blocks: RegistrySet::Entries(Vec::new()),
            speed,
            correct_for_drops,
        };
        rule.set_blocks(blocks)?;
        Ok(rule)
    }
    pub fn blocks(&self) -> &RegistrySet<Material> {
        &self.blocks
    }
    pub fn set_blocks(&mut self, blocks: RegistrySet<Material>) -> InventoryResult<()> {
        if matches!(&blocks, RegistrySet::Entries(entries) if entries.iter().any(|block| !block.is_block()))
        {
            return Err(InventoryError::InvalidMaterial);
        }
        self.blocks = blocks;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolComponent {
    pub default_mining_speed: f32,
    damage_per_block: i32,
    pub rules: Vec<ToolRule>,
}

impl Default for ToolComponent {
    fn default() -> Self {
        Self {
            default_mining_speed: 1.0,
            damage_per_block: 0,
            rules: Vec::new(),
        }
    }
}

impl ToolComponent {
    pub fn damage_per_block(&self) -> i32 {
        self.damage_per_block
    }
    pub fn set_damage_per_block(&mut self, damage: i32) -> InventoryResult<()> {
        if damage < 0 {
            return Err(InventoryError::InvalidValue("tool damage per block"));
        }
        self.damage_per_block = damage;
        Ok(())
    }
    pub fn add_rule(
        &mut self,
        blocks: RegistrySet<Material>,
        speed: Option<f32>,
        correct_for_drops: Option<bool>,
    ) -> InventoryResult<ToolRule> {
        let rule = ToolRule::new(blocks, speed, correct_for_drops)?;
        self.rules.push(rule.clone());
        Ok(rule)
    }
    pub fn remove_rule(&mut self, rule: &ToolRule) -> bool {
        if let Some(index) = self.rules.iter().position(|candidate| candidate == rule) {
            self.rules.remove(index);
            return true;
        }
        false
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EquippableComponent {
    pub slot: EquipmentSlot,
    pub equip_sound: Option<Key>,
    pub model: Option<Key>,
    pub camera_overlay: Option<Key>,
    pub allowed_entities: Option<RegistrySet<Key>>,
    pub dispensable: bool,
    pub swappable: bool,
    pub damage_on_hurt: bool,
    pub equip_on_interact: bool,
    pub can_be_sheared: bool,
    pub shearing_sound: Option<Key>,
}

impl Default for EquippableComponent {
    fn default() -> Self {
        Self {
            slot: EquipmentSlot::Head,
            equip_sound: Key::new("item.armor.equip_generic").ok(),
            model: None,
            camera_overlay: None,
            allowed_entities: None,
            dispensable: true,
            swappable: true,
            damage_on_hurt: true,
            equip_on_interact: false,
            can_be_sheared: false,
            shearing_sound: Key::new("item.shears.snip").ok(),
        }
    }
}

use super::{Configuration, ConfigurationValue};
use ConfigurationValue::{Boolean, Color, Float, Integer, List, Map, Text};

/// Configuration values exposed by Bukkit's component serialization interfaces.
pub trait ConfigurationSerializable {
    fn serialize_configuration(&self) -> Configuration;
}

fn text_field(key: &str, value: &Key) -> (String, ConfigurationValue) {
    (key.into(), Text(value.to_string()))
}

fn holder_set<T>(set: &RegistrySet<T>, get_key: impl Fn(&T) -> &Key) -> ConfigurationValue {
    match set {
        RegistrySet::Entries(entries) => List(
            entries
                .iter()
                .map(|entry| Text(get_key(entry).to_string()))
                .collect(),
        ),
        RegistrySet::Tag(tag) => Text(format!("#{tag}")),
    }
}

impl ConfigurationSerializable for CustomModelDataComponent {
    fn serialize_configuration(&self) -> Configuration {
        Configuration::from([
            (
                "floats".into(),
                List(self.floats.iter().copied().map(Float).collect()),
            ),
            (
                "flags".into(),
                List(self.flags.iter().copied().map(Boolean).collect()),
            ),
            (
                "strings".into(),
                List(self.strings.iter().cloned().map(Text).collect()),
            ),
            (
                "colors".into(),
                List(self.colors.iter().copied().map(Color).collect()),
            ),
        ])
    }
}
impl ConfigurationSerializable for EquippableComponent {
    fn serialize_configuration(&self) -> Configuration {
        let slot = match self.slot {
            EquipmentSlot::Hand => "HAND",
            EquipmentSlot::OffHand => "OFF_HAND",
            EquipmentSlot::Feet => "FEET",
            EquipmentSlot::Legs => "LEGS",
            EquipmentSlot::Chest => "CHEST",
            EquipmentSlot::Head => "HEAD",
            EquipmentSlot::Body => "BODY",
            EquipmentSlot::Saddle => "SADDLE",
        };
        let mut map = Configuration::from([
            ("slot".into(), Text(slot.into())),
            ("dispensable".into(), Boolean(self.dispensable)),
            ("swappable".into(), Boolean(self.swappable)),
            ("damage-on-hurt".into(), Boolean(self.damage_on_hurt)),
            ("equip-on-interact".into(), Boolean(self.equip_on_interact)),
            ("can-be-sheared".into(), Boolean(self.can_be_sheared)),
        ]);
        for (field, value) in [
            ("equip-sound", &self.equip_sound),
            ("model", &self.model),
            ("camera-overlay", &self.camera_overlay),
            ("shearing-sound", &self.shearing_sound),
        ] {
            map.extend(value.as_ref().map(|value| text_field(field, value)));
        }
        if let Some(entities) = &self.allowed_entities {
            map.insert("allowed-entities".into(), holder_set(entities, |key| key));
        }
        map
    }
}
impl ConfigurationSerializable for FoodComponent {
    fn serialize_configuration(&self) -> Configuration {
        Configuration::from([
            ("nutrition".into(), Integer(self.nutrition)),
            ("saturation".into(), Float(self.saturation)),
            ("can-always-eat".into(), Boolean(self.can_always_eat)),
        ])
    }
}
impl ConfigurationSerializable for JukeboxPlayableComponent {
    fn serialize_configuration(&self) -> Configuration {
        Configuration::from([text_field("song", &self.song_key)])
    }
}
impl ConfigurationSerializable for ToolComponent {
    fn serialize_configuration(&self) -> Configuration {
        Configuration::from([
            (
                "default-mining-speed".into(),
                Float(self.default_mining_speed),
            ),
            ("damage-per-block".into(), Integer(self.damage_per_block)),
            (
                "rules".into(),
                List(
                    self.rules
                        .iter()
                        .map(|rule| Map(rule.serialize_configuration()))
                        .collect(),
                ),
            ),
        ])
    }
}
impl ConfigurationSerializable for ToolRule {
    fn serialize_configuration(&self) -> Configuration {
        let mut map =
            Configuration::from([("blocks".into(), holder_set(&self.blocks, Material::key))]);
        map.extend(self.speed.map(|speed| ("speed".into(), Float(speed))));
        map.extend(
            self.correct_for_drops
                .map(|correct| ("correct-for-drops".into(), Boolean(correct))),
        );
        map
    }
}
impl ConfigurationSerializable for UseCooldownComponent {
    fn serialize_configuration(&self) -> Configuration {
        let mut map = Configuration::from([("seconds".into(), Float(self.seconds))]);
        map.extend(
            self.group
                .as_ref()
                .map(|group| text_field("cooldown-group", group)),
        );
        map
    }
}
