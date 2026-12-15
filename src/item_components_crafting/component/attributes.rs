use super::super::{Identifier, equipment::EquipmentSlot};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(i32)]
pub enum EquipmentSlotGroup {
    #[default]
    Any,
    Mainhand,
    Offhand,
    Hand,
    Feet,
    Legs,
    Chest,
    Head,
    Armor,
    Body,
    Saddle,
}
impl EquipmentSlotGroup {
    pub const ALL: [Self; 11] = [
        Self::Any,
        Self::Mainhand,
        Self::Offhand,
        Self::Hand,
        Self::Feet,
        Self::Legs,
        Self::Chest,
        Self::Head,
        Self::Armor,
        Self::Body,
        Self::Saddle,
    ];
    pub fn from_id(id: i32) -> Self {
        usize::try_from(id)
            .ok()
            .and_then(|index| Self::ALL.get(index))
            .copied()
            .unwrap_or_default()
    }
    pub fn test(self, slot: EquipmentSlot) -> bool {
        use EquipmentSlot as Slot;
        match self {
            Self::Any => true,
            Self::Hand => matches!(slot, Slot::Mainhand | Slot::Offhand),
            Self::Armor => slot.is_armor(),
            Self::Mainhand => slot == Slot::Mainhand,
            Self::Offhand => slot == Slot::Offhand,
            Self::Feet => slot == Slot::Feet,
            Self::Legs => slot == Slot::Legs,
            Self::Chest => slot == Slot::Chest,
            Self::Head => slot == Slot::Head,
            Self::Body => slot == Slot::Body,
            Self::Saddle => slot == Slot::Saddle,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum AttributeOperation {
    AddValue,
    AddMultipliedBase,
    AddMultipliedTotal,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AttributeDisplay {
    #[default]
    Default,
    Hidden,
    Override {
        value: Value,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttributeEntry {
    #[serde(rename = "type")]
    pub attribute: Identifier,
    pub id: Identifier,
    pub amount: f64,
    pub operation: AttributeOperation,
    #[serde(default, skip_serializing_if = "is_any")]
    pub slot: EquipmentSlotGroup,
    #[serde(default, skip_serializing_if = "is_default")]
    pub display: AttributeDisplay,
}
fn is_any(value: &EquipmentSlotGroup) -> bool {
    *value == EquipmentSlotGroup::Any
}
fn is_default(value: &AttributeDisplay) -> bool {
    *value == AttributeDisplay::Default
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemAttributeModifiers(pub Vec<AttributeEntry>);
impl ItemAttributeModifiers {
    pub fn with_modifier_added(&self, mut entry: AttributeEntry) -> Self {
        let mut entries = self.0.clone();
        entries.retain(|old| old.attribute != entry.attribute || old.id != entry.id);
        entry.display = AttributeDisplay::Default;
        entries.push(entry);
        Self(entries)
    }
    pub fn for_group(&self, group: EquipmentSlotGroup) -> impl Iterator<Item = &AttributeEntry> {
        self.0.iter().filter(move |entry| entry.slot == group)
    }
    pub fn for_slot(&self, slot: EquipmentSlot) -> impl Iterator<Item = &AttributeEntry> {
        self.0.iter().filter(move |entry| entry.slot.test(slot))
    }
    pub fn compute(&self, attribute: &Identifier, base: f64, slot: EquipmentSlot) -> f64 {
        self.for_slot(slot)
            .filter(|entry| &entry.attribute == attribute)
            .fold(base, |value, entry| {
                value
                    + match entry.operation {
                        AttributeOperation::AddValue => entry.amount,
                        AttributeOperation::AddMultipliedBase => entry.amount * base,
                        AttributeOperation::AddMultipliedTotal => entry.amount * value,
                    }
            })
    }
}

/// Attribute tooltip inputs supplied by the viewer and the attribute registry.
pub trait AttributeTooltipContext {
    fn player_base_value(&self, attribute: &str) -> Option<f64>;
    fn description_id(&self, attribute: &Identifier) -> String;
    fn color(&self, attribute: &Identifier, positive: bool) -> &str;
}

impl AttributeEntry {
    pub fn tooltip(&self, context: &dyn AttributeTooltipContext) -> Option<Value> {
        match &self.display {
            AttributeDisplay::Hidden => return None,
            AttributeDisplay::Override { value } => return Some(value.clone()),
            AttributeDisplay::Default => {}
        }
        let base = match self.id.as_str() {
            "minecraft:base_attack_damage" => context.player_base_value("minecraft:attack_damage"),
            "minecraft:base_attack_speed" => context.player_base_value("minecraft:attack_speed"),
            _ => None,
        };
        let amount = self.amount + base.unwrap_or(0.0);
        let display_amount = if self.operation != AttributeOperation::AddValue {
            amount * 100.0
        } else if self.attribute.as_str() == "minecraft:knockback_resistance" {
            amount * 10.0
        } else {
            amount
        };
        let (format, amount, color) = if base.is_some() {
            ("equals", display_amount, "dark_green")
        } else if amount > 0.0 {
            ("plus", display_amount, context.color(&self.attribute, true))
        } else if amount < 0.0 {
            (
                "take",
                -display_amount,
                context.color(&self.attribute, false),
            )
        } else {
            return None;
        };
        let decimal = if amount.is_infinite() {
            if amount.is_sign_negative() {
                "-∞".into()
            } else {
                "∞".into()
            }
        } else {
            format!("{amount:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        };
        let translation = serde_json::json!({
            "translate": format!("attribute.modifier.{format}.{}", self.operation as i32),
            "with": [decimal, {"translate": context.description_id(&self.attribute)}],
        });
        Some(if base.is_some() {
            serde_json::json!({"text":" ","extra":[translation],"color":color})
        } else {
            let mut translation = translation;
            translation["color"] = serde_json::json!(color);
            translation
        })
    }
}
