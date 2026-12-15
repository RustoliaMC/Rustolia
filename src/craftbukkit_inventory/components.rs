use super::{
    ComponentValue as Value, CraftMetaItem, EquipmentSlot, InventoryError, InventoryResult,
    Material, MetaMap,
};

pub trait ItemMetaComponent: Sized {
    const KEY: &'static str;
    fn serialize(&self) -> MetaMap;
    fn deserialize(map: &MetaMap) -> InventoryResult<Self>;
}

impl CraftMetaItem {
    pub fn typed_component<T: ItemMetaComponent>(&self) -> InventoryResult<Option<T>> {
        match self.component(T::KEY) {
            Some(Value::Map(map)) => T::deserialize(map).map(Some),
            Some(_) => Err(InventoryError::InvalidComponent),
            None => Ok(None),
        }
    }

    pub fn set_typed_component<T: ItemMetaComponent>(&mut self, component: Option<&T>) {
        if let Some(component) = component {
            self.set_component(T::KEY, Value::Map(component.serialize()));
        } else {
            self.clear_component(T::KEY);
        }
    }
}

fn int(map: &MetaMap, key: &str, default: i32) -> InventoryResult<i32> {
    match map.get(key) {
        Some(Value::Int(value)) => {
            i32::try_from(*value).map_err(|_| InventoryError::InvalidComponent)
        }
        Some(_) => Err(InventoryError::InvalidComponent),
        None => Ok(default),
    }
}

fn float(map: &MetaMap, key: &str, default: f32) -> InventoryResult<f32> {
    match map.get(key) {
        Some(value) => value
            .as_float()
            .map(|value| value as f32)
            .ok_or(InventoryError::InvalidComponent),
        None => Ok(default),
    }
}

fn bool_field(map: &MetaMap, key: &str, default: bool) -> InventoryResult<bool> {
    match map.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(InventoryError::InvalidComponent),
        None => Ok(default),
    }
}

fn key_field(map: &MetaMap, key: &str) -> InventoryResult<Option<String>> {
    match map.get(key) {
        Some(Value::Text(value)) => Material::new(value)
            .map(|key| Some(key.key().into()))
            .map_err(|_| InventoryError::InvalidComponent),
        Some(_) => Err(InventoryError::InvalidComponent),
        None => Ok(None),
    }
}

fn list<T>(
    map: &MetaMap,
    key: &str,
    convert: impl Fn(&Value) -> Option<T>,
) -> InventoryResult<Vec<T>> {
    match map.get(key) {
        Some(Value::List(values)) => values
            .iter()
            .map(|value| convert(value).ok_or(InventoryError::InvalidComponent))
            .collect(),
        Some(_) => Err(InventoryError::InvalidComponent),
        None => Ok(Vec::new()),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CraftFoodComponent {
    pub nutrition: i32,
    pub saturation: f32,
    pub can_always_eat: bool,
}

impl ItemMetaComponent for CraftFoodComponent {
    const KEY: &'static str = "food";
    fn serialize(&self) -> MetaMap {
        MetaMap::from([
            ("nutrition".into(), self.nutrition.into()),
            (
                "saturation".into(),
                Value::float(f64::from(self.saturation)),
            ),
            ("can-always-eat".into(), self.can_always_eat.into()),
        ])
    }
    fn deserialize(map: &MetaMap) -> InventoryResult<Self> {
        let nutrition = int(map, "nutrition", 0)?;
        if nutrition < 0 {
            return Err(InventoryError::InvalidComponent);
        }
        Ok(Self {
            nutrition,
            saturation: float(map, "saturation", 0.0)?,
            can_always_eat: bool_field(map, "can-always-eat", false)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftUseCooldownComponent {
    pub seconds: f32,
    pub cooldown_group: Option<String>,
}

impl ItemMetaComponent for CraftUseCooldownComponent {
    const KEY: &'static str = "use_cooldown";
    fn serialize(&self) -> MetaMap {
        let mut result = MetaMap::from([("seconds".into(), Value::float(f64::from(self.seconds)))]);
        if let Some(group) = &self.cooldown_group {
            result.insert("cooldown-group".into(), group.clone().into());
        }
        result
    }
    fn deserialize(map: &MetaMap) -> InventoryResult<Self> {
        Ok(Self {
            seconds: float(map, "seconds", 0.0)?,
            cooldown_group: key_field(map, "cooldown-group")?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftJukeboxComponent {
    pub song: String,
}

impl ItemMetaComponent for CraftJukeboxComponent {
    const KEY: &'static str = "jukebox_playable";
    fn serialize(&self) -> MetaMap {
        MetaMap::from([("song".into(), self.song.clone().into())])
    }
    fn deserialize(map: &MetaMap) -> InventoryResult<Self> {
        Ok(Self {
            song: key_field(map, "song")?.ok_or(InventoryError::InvalidComponent)?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CraftCustomModelDataComponent {
    pub floats: Vec<f32>,
    pub flags: Vec<bool>,
    pub strings: Vec<String>,
    pub colors: Vec<u32>,
}

impl ItemMetaComponent for CraftCustomModelDataComponent {
    const KEY: &'static str = "custom_model_data";
    fn serialize(&self) -> MetaMap {
        MetaMap::from([
            (
                "floats".into(),
                Value::List(
                    self.floats
                        .iter()
                        .map(|&value| Value::float(f64::from(value)))
                        .collect(),
                ),
            ),
            (
                "flags".into(),
                Value::List(self.flags.iter().copied().map(Value::Bool).collect()),
            ),
            (
                "strings".into(),
                Value::List(self.strings.iter().cloned().map(Value::Text).collect()),
            ),
            (
                "colors".into(),
                Value::List(
                    self.colors
                        .iter()
                        .map(|&value| Value::Int(i64::from(value)))
                        .collect(),
                ),
            ),
        ])
    }
    fn deserialize(map: &MetaMap) -> InventoryResult<Self> {
        Ok(Self {
            floats: list(map, "floats", |value| {
                value.as_float().map(|value| value as f32)
            })?,
            flags: list(map, "flags", |value| match value {
                Value::Bool(value) => Some(*value),
                _ => None,
            })?,
            strings: list(map, "strings", |value| match value {
                Value::Text(value) => Some(value.clone()),
                _ => None,
            })?,
            colors: list(map, "colors", |value| match value {
                Value::Int(value) if (0..=0xff_ffff).contains(value) => Some(*value as u32),
                _ => None,
            })?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HolderSet {
    Keys(Vec<String>),
    Tag(String),
}

impl HolderSet {
    fn serialize(&self) -> Value {
        match self {
            Self::Keys(keys) => Value::List(keys.iter().cloned().map(Value::Text).collect()),
            Self::Tag(tag) => Value::Text(format!("#{tag}")),
        }
    }

    fn deserialize(value: &Value) -> InventoryResult<Self> {
        let key = |value: &str| {
            Material::new(value)
                .map(|key| key.key().to_owned())
                .map_err(|_| InventoryError::InvalidComponent)
        };
        match value {
            Value::Text(tag) => Ok(Self::Tag(key(tag
                .strip_prefix('#')
                .ok_or(InventoryError::InvalidComponent)?)?)),
            Value::List(values) => Ok(Self::Keys(
                values
                    .iter()
                    .map(|value| match value {
                        Value::Text(value) => key(value),
                        _ => Err(InventoryError::InvalidComponent),
                    })
                    .collect::<InventoryResult<_>>()?,
            )),
            _ => Err(InventoryError::InvalidComponent),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftToolRule {
    pub blocks: HolderSet,
    pub speed: Option<f32>,
    pub correct_for_drops: Option<bool>,
}

impl CraftToolRule {
    pub fn serialize(&self) -> MetaMap {
        let mut result = MetaMap::from([("blocks".into(), self.blocks.serialize())]);
        if let Some(speed) = self.speed {
            result.insert("speed".into(), Value::float(f64::from(speed)));
        }
        if let Some(correct) = self.correct_for_drops {
            result.insert("correct-for-drops".into(), correct.into());
        }
        result
    }

    pub fn deserialize(map: &MetaMap) -> InventoryResult<Self> {
        Ok(Self {
            blocks: HolderSet::deserialize(
                map.get("blocks").ok_or(InventoryError::InvalidComponent)?,
            )?,
            speed: map
                .contains_key("speed")
                .then(|| float(map, "speed", 0.0))
                .transpose()?,
            correct_for_drops: map
                .contains_key("correct-for-drops")
                .then(|| bool_field(map, "correct-for-drops", false))
                .transpose()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CraftToolComponent {
    pub default_mining_speed: f32,
    pub damage_per_block: i32,
    pub rules: Vec<CraftToolRule>,
}

impl Default for CraftToolComponent {
    fn default() -> Self {
        Self {
            default_mining_speed: 1.0,
            damage_per_block: 1,
            rules: Vec::new(),
        }
    }
}

impl ItemMetaComponent for CraftToolComponent {
    const KEY: &'static str = "tool";
    fn serialize(&self) -> MetaMap {
        MetaMap::from([
            (
                "default-mining-speed".into(),
                Value::float(f64::from(self.default_mining_speed)),
            ),
            ("damage-per-block".into(), self.damage_per_block.into()),
            (
                "rules".into(),
                Value::List(
                    self.rules
                        .iter()
                        .map(|rule| Value::Map(rule.serialize()))
                        .collect(),
                ),
            ),
        ])
    }
    fn deserialize(map: &MetaMap) -> InventoryResult<Self> {
        Ok(Self {
            default_mining_speed: float(map, "default-mining-speed", 1.0)?,
            damage_per_block: int(map, "damage-per-block", 1)?,
            rules: list(map, "rules", |value| match value {
                Value::Map(rule) => CraftToolRule::deserialize(rule).ok(),
                _ => None,
            })?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CraftEquippableComponent {
    pub slot: EquipmentSlot,
    pub equip_sound: String,
    pub model: Option<String>,
    pub camera_overlay: Option<String>,
    pub allowed_entities: Option<HolderSet>,
    pub dispensable: bool,
    pub swappable: bool,
    pub damage_on_hurt: bool,
    pub equip_on_interact: bool,
    pub can_be_sheared: bool,
    pub shearing_sound: String,
}

impl Default for CraftEquippableComponent {
    fn default() -> Self {
        Self {
            slot: EquipmentSlot::Head,
            equip_sound: "minecraft:item.armor.equip_generic".into(),
            model: None,
            camera_overlay: None,
            allowed_entities: None,
            dispensable: true,
            swappable: true,
            damage_on_hurt: true,
            equip_on_interact: false,
            can_be_sheared: false,
            shearing_sound: "minecraft:item.shears.snip".into(),
        }
    }
}

const EQUIPMENT_SLOTS: &[(EquipmentSlot, &str)] = &[
    (EquipmentSlot::MainHand, "HAND"),
    (EquipmentSlot::OffHand, "OFF_HAND"),
    (EquipmentSlot::Feet, "FEET"),
    (EquipmentSlot::Legs, "LEGS"),
    (EquipmentSlot::Chest, "CHEST"),
    (EquipmentSlot::Head, "HEAD"),
    (EquipmentSlot::Body, "BODY"),
    (EquipmentSlot::Saddle, "SADDLE"),
];

impl ItemMetaComponent for CraftEquippableComponent {
    const KEY: &'static str = "equippable";
    fn serialize(&self) -> MetaMap {
        let slot = EQUIPMENT_SLOTS
            .iter()
            .find(|&&(slot, _)| self.slot == slot)
            .map_or("HEAD", |entry| entry.1);
        let mut result = MetaMap::from([
            ("slot".into(), slot.into()),
            ("equip-sound".into(), self.equip_sound.clone().into()),
            ("dispensable".into(), self.dispensable.into()),
            ("swappable".into(), self.swappable.into()),
            ("damage-on-hurt".into(), self.damage_on_hurt.into()),
            ("equip-on-interact".into(), self.equip_on_interact.into()),
            ("can-be-sheared".into(), self.can_be_sheared.into()),
            ("shearing-sound".into(), self.shearing_sound.clone().into()),
        ]);
        if let Some(model) = &self.model {
            result.insert("model".into(), model.clone().into());
        }
        if let Some(overlay) = &self.camera_overlay {
            result.insert("camera-overlay".into(), overlay.clone().into());
        }
        if let Some(entities) = &self.allowed_entities {
            result.insert("allowed-entities".into(), entities.serialize());
        }
        result
    }
    fn deserialize(map: &MetaMap) -> InventoryResult<Self> {
        let default = Self::default();
        let slot = match map.get("slot") {
            Some(Value::Text(name)) => EQUIPMENT_SLOTS
                .iter()
                .find_map(|&(slot, key)| (key == name).then_some(slot))
                .ok_or(InventoryError::InvalidComponent)?,
            Some(_) => return Err(InventoryError::InvalidComponent),
            None => default.slot,
        };
        Ok(Self {
            slot,
            equip_sound: key_field(map, "equip-sound")?.unwrap_or(default.equip_sound),
            model: key_field(map, "model")?,
            camera_overlay: key_field(map, "camera-overlay")?,
            allowed_entities: map
                .get("allowed-entities")
                .map(HolderSet::deserialize)
                .transpose()?,
            dispensable: bool_field(map, "dispensable", true)?,
            swappable: bool_field(map, "swappable", true)?,
            damage_on_hurt: bool_field(map, "damage-on-hurt", true)?,
            equip_on_interact: bool_field(map, "equip-on-interact", false)?,
            can_be_sheared: bool_field(map, "can-be-sheared", false)?,
            shearing_sound: key_field(map, "shearing-sound")?.unwrap_or(default.shearing_sound),
        })
    }
}
