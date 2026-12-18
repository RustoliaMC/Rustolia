//! Legacy Bukkit material data. Typed accessors implement the original byte
//! layouts, including the historical defaults for unsupported facings.
use super::block::BlockFace;
use std::fmt;

mod catalog;
mod entities;
pub mod types;
mod values;

pub use catalog::Material;
pub use entities::LegacyEntityType;
pub use values::*;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct MaterialData {
    material: Material,
    data: u8,
}

/// The arguments passed to Bukkit's legacy item-stack constructor. A host
/// resolves this material and damage into its item registry representation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LegacyItemStack {
    pub material: Material,
    pub amount: i32,
    pub durability: i16,
}

impl MaterialData {
    pub const fn new(material: Material, data: u8) -> Self {
        Self { material, data }
    }
    pub const fn data(&self) -> u8 {
        self.data
    }
    pub fn set_data(&mut self, data: u8) {
        self.data = data;
    }
    pub const fn item_type(&self) -> &Material {
        &self.material
    }
    pub fn to_empty_item_stack(&self) -> LegacyItemStack {
        self.to_item_stack(0)
    }
    pub fn to_item_stack(&self, amount: i32) -> LegacyItemStack {
        LegacyItemStack {
            material: self.material.clone(),
            amount,
            durability: i16::from(self.data as i8),
        }
    }
}

impl fmt::Display for MaterialData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({})", self.material.name(), self.data as i8)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaterialError {
    UnsupportedFace(BlockFace),
    UnsupportedMaterial,
    IncompatibleSpecies(TreeSpecies),
}

impl fmt::Display for MaterialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFace(face) => write!(f, "unsupported face {face:?}"),
            Self::UnsupportedMaterial => f.write_str("unsupported legacy material"),
            Self::IncompatibleSpecies(species) => {
                write!(f, "incompatible tree species {species:?}")
            }
        }
    }
}

impl std::error::Error for MaterialError {}

pub trait Directional {
    fn facing(&self) -> Option<BlockFace>;
    fn set_facing_direction(&mut self, face: BlockFace);
}
pub trait Attachable: Directional {
    fn attached_face(&self) -> Option<BlockFace>;
}
/// The shared facing behavior of the legacy abstract attachable class.
pub trait SimpleAttachableMaterialData: Attachable {
    fn facing_from_attachment(&self) -> Option<BlockFace> {
        self.attached_face().map(BlockFace::opposite)
    }
}
pub trait Colorable {
    fn color(&self) -> Option<DyeColor>;
    fn set_color(&mut self, color: DyeColor);
}
pub trait Openable {
    fn is_open(&self) -> bool;
    fn set_open(&mut self, open: bool);
}
pub trait Redstone {
    fn is_powered(&self) -> bool;
}
pub trait PressureSensor {
    fn is_pressed(&self) -> bool;
}
pub trait TexturedMaterial {
    fn textures(&self) -> &'static [Material];
    fn material(&self) -> Option<&'static Material>;
    fn set_material(&mut self, material: &Material);
}

macro_rules! value {
    ($name:ident $(, $default:ident $(, $byte:expr)?)?) => {
        #[derive(Clone, Debug, Eq, Hash, PartialEq)]
        pub struct $name(MaterialData);
        impl $name {
            pub const fn new(material: Material, data: u8) -> Self {
                Self(MaterialData::new(material, data))
            }
            pub const fn data(&self) -> u8 { self.0.data() }
            pub fn set_data(&mut self, data: u8) { self.0.set_data(data); }
            pub const fn item_type(&self) -> &Material { self.0.item_type() }
            pub const fn as_material_data(&self) -> &MaterialData { &self.0 }
            pub fn to_item_stack(&self, amount: i32) -> LegacyItemStack {
                self.0.to_item_stack(amount)
            }
        }
        impl From<MaterialData> for $name {
            fn from(data: MaterialData) -> Self { Self(data) }
        }
        impl From<$name> for MaterialData {
            fn from(value: $name) -> Self { value.0 }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }
        $(impl Default for $name {
            fn default() -> Self { Self::new(Material::$default, value!(@byte $($byte)?)) }
        })?
    };
    (@byte $byte:expr) => { $byte };
    (@byte) => { 0 };
}

macro_rules! flag {
    ($get:ident, $set:ident, $bit:expr, $keep:expr) => {
        pub fn $get(&self) -> bool {
            self.data() & $bit != 0
        }
        pub fn $set(&mut self, enabled: bool) {
            self.set_data((self.data() & $keep) | if enabled { $bit } else { 0 });
        }
    };
}
macro_rules! power {
    ($name:ident, $this:ident, $powered:expr) => {
        impl Redstone for $name {
            fn is_powered(&$this) -> bool { $powered }
        }
    };
}
macro_rules! openable {
    ($name:ident) => {
        impl Openable for $name {
            fn is_open(&self) -> bool {
                self.data() & 4 != 0
            }
            fn set_open(&mut self, open: bool) {
                self.set_data((self.data() & !4) | if open { 4 } else { 0 });
            }
        }
    };
}

mod directional;
mod misc;
mod rail;
mod wood;

pub use directional::*;
pub use misc::*;
pub use rail::*;
pub use wood::*;
