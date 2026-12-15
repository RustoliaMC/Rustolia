//! Equipment slots, assets, equipping and armor trim registries.
use super::{HolderSet, Identifier, ItemStack, ItemTemplate, is_false, is_true, vanilla_id, yes};
use serde::{Deserialize, Serialize};

pub mod assets;
pub mod trim;
pub type AllowedEntitiesProvider<'a> =
    dyn Fn(&dyn Fn(&Identifier) -> Option<HolderSet>) -> Option<HolderSet> + 'a;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EquipmentAsset;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(i32)]
pub enum EquipmentSlot {
    #[default]
    Mainhand = 0,
    Feet = 1,
    Legs = 2,
    Chest = 3,
    Head = 4,
    Offhand = 5,
    Body = 6,
    Saddle = 7,
}
impl EquipmentSlot {
    pub const ALL: [Self; 8] = [
        Self::Mainhand,
        Self::Feet,
        Self::Legs,
        Self::Chest,
        Self::Head,
        Self::Offhand,
        Self::Body,
        Self::Saddle,
    ];
    pub fn is_armor(self) -> bool {
        matches!(
            self,
            Self::Feet | Self::Legs | Self::Chest | Self::Head | Self::Body
        )
    }
    pub fn from_id(id: i32) -> Self {
        usize::try_from(id)
            .ok()
            .and_then(|index| Self::ALL.get(index))
            .copied()
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArmorType {
    Helmet,
    Chestplate,
    Leggings,
    Boots,
    Body,
}

impl ArmorType {
    pub fn slot(self) -> EquipmentSlot {
        match self {
            Self::Helmet => EquipmentSlot::Head,
            Self::Chestplate => EquipmentSlot::Chest,
            Self::Leggings => EquipmentSlot::Legs,
            Self::Boots => EquipmentSlot::Feet,
            Self::Body => EquipmentSlot::Body,
        }
    }
    pub fn durability(self, multiplier: i32) -> i32 {
        let unit: i32 = match self {
            Self::Helmet => 11,
            Self::Chestplate | Self::Body => 16,
            Self::Leggings => 15,
            Self::Boots => 13,
        };
        unit.wrapping_mul(multiplier)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Sound {
    Reference(Identifier),
    Direct {
        sound_id: Identifier,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<f32>,
    },
}

fn generic_equip() -> Sound {
    Sound::Reference(vanilla_id("item.armor.equip_generic"))
}
fn shears_snip() -> Sound {
    Sound::Reference(vanilla_id("item.shears.snip"))
}
fn is_generic_equip(sound: &Sound) -> bool {
    *sound == generic_equip()
}
fn is_shears_snip(sound: &Sound) -> bool {
    *sound == shears_snip()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Equippable {
    pub slot: EquipmentSlot,
    #[serde(default = "generic_equip", skip_serializing_if = "is_generic_equip")]
    pub equip_sound: Sound,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<Identifier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_overlay: Option<Identifier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_entities: Option<HolderSet>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub dispensable: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub swappable: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub damage_on_hurt: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub equip_on_interact: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub can_be_sheared: bool,
    #[serde(default = "shears_snip", skip_serializing_if = "is_shears_snip")]
    pub shearing_sound: Sound,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EquipResult {
    Pass,
    Fail,
    Success { displaced_to_inventory: ItemStack },
}

impl Equippable {
    pub fn new(slot: EquipmentSlot) -> Self {
        Self {
            slot,
            equip_sound: generic_equip(),
            asset_id: None,
            camera_overlay: None,
            allowed_entities: None,
            dispensable: true,
            swappable: true,
            damage_on_hurt: true,
            equip_on_interact: false,
            can_be_sheared: false,
            shearing_sound: shears_snip(),
        }
    }

    pub fn can_be_equipped_by(
        &self,
        entity: &Identifier,
        tags: &impl Fn(&Identifier) -> Vec<Identifier>,
    ) -> bool {
        self.allowed_entities
            .as_ref()
            .is_none_or(|allowed| allowed.contains(entity, tags))
    }

    /// The callback owns the pre-swap event and receives the two original stacks.
    pub fn swap(
        &self,
        hand: &mut ItemStack,
        equipped: &mut ItemStack,
        rules: SwapRules,
        approve: impl FnOnce(&ItemTemplate, &ItemStack) -> bool,
    ) -> EquipResult {
        let Some(in_hand) = hand.as_mut().filter(|stack| !stack.is_empty()) else {
            return EquipResult::Pass;
        };
        if !rules.can_use_slot || !rules.entity_allowed {
            return EquipResult::Pass;
        }
        if (rules.prevent_armor_change && !rules.creative)
            || equipped
                .as_ref()
                .is_some_and(|stack| in_hand.same_item_and_components(stack))
            || !approve(in_hand, equipped)
        {
            return EquipResult::Fail;
        }
        let old = equipped.take().filter(|stack| !stack.is_empty());
        let displaced_to_inventory = if in_hand.count <= 1 {
            *equipped = Some(in_hand.clone());
            if old.is_some() || !rules.creative {
                *hand = old;
            }
            None
        } else {
            let mut one = in_hand.clone();
            one.count = 1;
            *equipped = Some(one);
            if !rules.creative {
                in_hand.count -= 1;
            }
            old
        };
        EquipResult::Success {
            displaced_to_inventory,
        }
    }

    pub fn equip_on_target(
        &self,
        hand: &mut ItemStack,
        equipped: &mut ItemStack,
        eligible: bool,
        alive: bool,
        client: bool,
    ) -> bool {
        let Some(stack) = hand.as_mut().filter(|stack| !stack.is_empty()) else {
            return false;
        };
        if !eligible || !alive || equipped.as_ref().is_some_and(|stack| !stack.is_empty()) {
            return false;
        }
        if !client {
            let mut piece = stack.clone();
            piece.count = 1;
            *equipped = Some(piece);
            stack.count -= 1;
            if stack.is_empty() {
                *hand = None;
            }
        }
        true
    }

    pub fn llama_swag(color: assets::DyeColor) -> Self {
        Self {
            equip_sound: Sound::Reference(vanilla_id("entity.llama.swag")),
            asset_id: Some(color.carpet()),
            allowed_entities: Some(HolderSet::Direct(vec![
                vanilla_id("llama"),
                vanilla_id("trader_llama"),
            ])),
            can_be_sheared: true,
            shearing_sound: Sound::Reference(vanilla_id("item.llama_carpet.unequip")),
            ..Self::new(EquipmentSlot::Body)
        }
    }

    pub fn saddle() -> Self {
        Self {
            equip_sound: Sound::Reference(vanilla_id("entity.horse.saddle")),
            asset_id: Some(vanilla_id("saddle")),
            allowed_entities: Some(HolderSet::Tag(vanilla_id("can_equip_saddle"))),
            equip_on_interact: true,
            can_be_sheared: true,
            shearing_sound: Sound::Reference(vanilla_id("item.saddle.unequip")),
            ..Self::new(EquipmentSlot::Saddle)
        }
    }

    pub fn harness(color: assets::DyeColor) -> Self {
        Self {
            equip_sound: Sound::Reference(vanilla_id("entity.happy_ghast.equip")),
            asset_id: Some(color.harness()),
            allowed_entities: Some(HolderSet::Tag(vanilla_id("can_equip_harness"))),
            equip_on_interact: true,
            can_be_sheared: true,
            shearing_sound: Sound::Reference(vanilla_id("entity.happy_ghast.unequip")),
            ..Self::new(EquipmentSlot::Body)
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SwapRules {
    pub can_use_slot: bool,
    pub entity_allowed: bool,
    pub prevent_armor_change: bool,
    pub creative: bool,
}
