use super::BlockFace;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Handle(pub u64);

pub type Key = String;
pub type Uuid = [u8; 16];
pub type Vector = [f64; 3];

/// Text captured at the adapter boundary. A server can retain its native
/// formatting by supplying serialized Adventure JSON or legacy section text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Component {
    Text(String),
    Legacy(String),
    Json(String),
}

impl Component {
    pub fn empty() -> Self {
        Self::Text(String::new())
    }
}

impl From<&str> for Component {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    pub world: Handle,
    pub position: Vector,
    pub yaw: f32,
    pub pitch: f32,
}

impl Location {
    pub fn block_position(self) -> [i32; 3] {
        self.position.map(|coordinate| coordinate.floor() as i32)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Block {
    pub world: Handle,
    pub position: [i32; 3],
}

impl Block {
    pub fn relative(self, face: BlockFace) -> Self {
        let offset = face.offset();
        let position = std::array::from_fn(|axis| self.position[axis].wrapping_add(offset[axis]));
        Self { position, ..self }
    }

    pub fn location(self) -> Location {
        Location {
            world: self.world,
            position: self.position.map(f64::from),
            yaw: 0.0,
            pitch: 0.0,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockData {
    pub material: Key,
    pub properties: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockState {
    pub block: Block,
    pub data: BlockData,
    pub block_entity_data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Chunk {
    pub world: Handle,
    pub x: i32,
    pub z: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EntitySnapshot {
    pub handle: Handle,
    pub entity_type: Key,
    pub location: Location,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemStack {
    pub material: Key,
    pub count: i32,
    pub components: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlayerProfile {
    pub name: Option<String>,
    pub id: Option<Uuid>,
    pub properties: Vec<ProfileProperty>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnchantmentOffer {
    pub enchantment: Key,
    pub level: i32,
    pub cost: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DamageSource {
    pub damage_type: Key,
    pub causing_entity: Option<Handle>,
    pub direct_entity: Option<Handle>,
    pub damage_location: Option<Location>,
}

impl DamageSource {
    pub fn generic() -> Self {
        Self {
            damage_type: "minecraft:generic".into(),
            causing_entity: None,
            direct_entity: None,
            damage_location: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    pub min: Vector,
    pub max: Vector,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandSource {
    pub sender: Handle,
    pub executor: Option<Handle>,
}

/// Raw-slot mapping captured from Bukkit's view adapter. Some views remap
/// player inventory slots or include slots backed by the top inventory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewSlot {
    pub inventory: Handle,
    pub local_slot: i32,
    pub item: Option<ItemStack>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryView {
    pub handle: Handle,
    pub top: Handle,
    pub bottom: Handle,
    pub player: Handle,
    pub viewers: Vec<Handle>,
    pub cursor: Option<ItemStack>,
    pub slots: BTreeMap<i32, ViewSlot>,
}

impl InventoryView {
    pub fn convert_slot(&self, raw_slot: i32) -> i32 {
        self.slots
            .get(&raw_slot)
            .map_or(raw_slot, |slot| slot.local_slot)
    }

    pub fn inventory_at(&self, raw_slot: i32) -> Option<Handle> {
        self.slots.get(&raw_slot).map(|slot| slot.inventory)
    }

    pub fn item_at(&self, raw_slot: i32) -> Option<&ItemStack> {
        self.slots
            .get(&raw_slot)
            .and_then(|slot| slot.item.as_ref())
    }

    pub fn set_item(&mut self, raw_slot: i32, item: Option<ItemStack>) -> Result<(), PayloadError> {
        let slot = self
            .slots
            .get_mut(&raw_slot)
            .ok_or(PayloadError::InvalidSlot)?;
        slot.item = item;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PayloadError {
    InvalidSlot,
    InvalidRedstoneCurrent,
    InvalidBrewTime,
    FluidMaterialChanged,
    InvalidEnchantCost,
    InvalidReviveHealth,
    InvalidDamageModifiers,
    InapplicableDamageModifier,
    EmptyCommand,
    InvalidChatFormat,
    UnsupportedOperation,
}

impl std::fmt::Display for PayloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidSlot => "slot is outside the captured view",
            Self::InvalidRedstoneCurrent => "redstone current must be between 0 and 15",
            Self::InvalidBrewTime => "brewing time is out of range",
            Self::FluidMaterialChanged => "fluid material must remain the same",
            Self::InvalidEnchantCost => "enchantment cost must be positive",
            Self::InvalidReviveHealth => "revive health is out of range",
            Self::InvalidDamageModifiers => {
                "damage modifiers must include base damage and match their formulas"
            }
            Self::InapplicableDamageModifier => "damage modifier does not apply to the event",
            Self::EmptyCommand => "command must contain at least one character",
            Self::InvalidChatFormat => "chat format is invalid",
            Self::UnsupportedOperation => "the event adapter does not support this operation",
        })
    }
}

impl std::error::Error for PayloadError {}
