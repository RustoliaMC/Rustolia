//! Player input, equipment, profile keys, and recipe placement.

use std::time::SystemTime;

use super::{EquipmentSlot, SlotProvider};

mod stacked_contents;

pub use stacked_contents::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ChatVisiblity {
    Full,
    System,
    Hidden,
}

pub type ChatVisibility = ChatVisiblity;

impl ChatVisiblity {
    pub const fn id(self) -> u8 {
        self as u8
    }
    pub const fn from_id(id: i32) -> Self {
        match id.rem_euclid(3) {
            1 => Self::System,
            2 => Self::Hidden,
            _ => Self::Full,
        }
    }

    pub const fn caption(self) -> &'static str {
        match self {
            Self::Full => "options.chat.visibility.full",
            Self::System => "options.chat.visibility.system",
            Self::Hidden => "options.chat.visibility.hidden",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Input {
    pub forward: bool,
    pub backward: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub shift: bool,
    pub sprint: bool,
}

impl Input {
    pub const EMPTY: Self = Self::from_flags(0);

    pub const fn flags(self) -> u8 {
        self.forward as u8
            | (self.backward as u8) << 1
            | (self.left as u8) << 2
            | (self.right as u8) << 3
            | (self.jump as u8) << 4
            | (self.shift as u8) << 5
            | (self.sprint as u8) << 6
    }

    pub const fn from_flags(flags: u8) -> Self {
        Self {
            forward: flags & 1 != 0,
            backward: flags & 2 != 0,
            left: flags & 4 != 0,
            right: flags & 8 != 0,
            jump: flags & 16 != 0,
            shift: flags & 32 != 0,
            sprint: flags & 64 != 0,
        }
    }
}

named_enum! {
    pub enum PlayerModelPart {
        Cape = 0 => "cape", Jacket = 1 => "jacket", LeftSleeve = 2 => "left_sleeve",
        RightSleeve = 3 => "right_sleeve", LeftPantsLeg = 4 => "left_pants_leg",
        RightPantsLeg = 5 => "right_pants_leg", Hat = 6 => "hat",
    }
}
impl PlayerModelPart {
    pub const fn bit(self) -> u8 {
        self.id()
    }
    pub const fn mask(self) -> u8 {
        1 << self.bit()
    }
    pub fn caption(self) -> String {
        format!("options.modelPart.{}", self.name())
    }
}

named_enum! { pub enum PlayerModelType { Wide = 0 => "wide", Slim = 1 => "slim" } }
impl PlayerModelType {
    pub fn by_legacy_services_name(name: Option<&str>) -> Self {
        Self::from_slim_flag(name == Some("slim"))
    }
    pub const fn legacy_services_name(self) -> &'static str {
        match self {
            Self::Wide => "default",
            Self::Slim => "slim",
        }
    }
    pub const fn slim_flag(self) -> bool {
        matches!(self, Self::Slim)
    }
    pub const fn from_slim_flag(slim: bool) -> Self {
        if slim { Self::Slim } else { Self::Wide }
    }
}

pub const PROFILE_PRIVATE_KEY_TAG: &str = "private_key";
pub const PROFILE_PUBLIC_KEY_TAG: &str = "public_key";
pub const PROFILE_REFRESHED_AFTER_TAG: &str = "refreshed_after";

#[derive(Clone, PartialEq, Eq)]
pub struct ProfileKeyPair<PrivateKey, PublicKey> {
    pub private_key: PrivateKey,
    pub public_key: PublicKey,
    pub refreshed_after: SystemTime,
}

impl<PrivateKey, PublicKey> ProfileKeyPair<PrivateKey, PublicKey> {
    pub fn due_refresh(&self) -> bool {
        self.due_refresh_at(SystemTime::now())
    }
    pub fn due_refresh_at(&self, now: SystemTime) -> bool {
        self.refreshed_after < now
    }
}

/// The selected hotbar entry supplies main-hand equipment directly.
#[derive(Debug, Clone)]
pub struct PlayerEquipment<T> {
    hotbar: [Option<T>; 9],
    selected: usize,
    equipment: [Option<T>; 7],
}

impl<T> Default for PlayerEquipment<T> {
    fn default() -> Self {
        Self {
            hotbar: [const { None }; 9],
            selected: 0,
            equipment: [const { None }; 7],
        }
    }
}

impl<T> PlayerEquipment<T> {
    pub fn hotbar(&self) -> &[Option<T>; 9] {
        &self.hotbar
    }
    pub fn hotbar_mut(&mut self) -> &mut [Option<T>; 9] {
        &mut self.hotbar
    }
    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.hotbar.len() {
            return false;
        }
        self.selected = index;
        true
    }

    pub fn get(&self, slot: EquipmentSlot) -> Option<&T> {
        if slot == EquipmentSlot::MainHand {
            self.hotbar[self.selected].as_ref()
        } else {
            self.equipment[usize::from(slot.id() - 1)].as_ref()
        }
    }

    pub fn set(&mut self, slot: EquipmentSlot, item: Option<T>) -> Option<T> {
        let entry = if slot == EquipmentSlot::MainHand {
            &mut self.hotbar[self.selected]
        } else {
            &mut self.equipment[usize::from(slot.id() - 1)]
        };
        std::mem::replace(entry, item)
    }

    pub fn is_empty(&self) -> bool {
        self.hotbar[self.selected].is_none() && self.equipment.iter().all(Option::is_none)
    }
}

impl<T> SlotProvider<Option<T>> for PlayerEquipment<T> {
    fn slot(&self, slot: i32) -> Option<&Option<T>> {
        let slot = EquipmentSlot::by_id(slot)?;
        if slot == EquipmentSlot::MainHand {
            self.hotbar.get(self.selected)
        } else {
            self.equipment.get(usize::from(slot.id() - 1))
        }
    }

    fn slot_mut(&mut self, slot: i32) -> Option<&mut Option<T>> {
        let slot = EquipmentSlot::by_id(slot)?;
        if slot == EquipmentSlot::MainHand {
            self.hotbar.get_mut(self.selected)
        } else {
            self.equipment.get_mut(usize::from(slot.id() - 1))
        }
    }
}
