//! Typed component catalog and immutable item component views for Paper 26.3.

use super::{Component, Key, Location};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

mod types;
pub use types::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ComponentError(pub &'static str);

impl fmt::Display for ComponentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for ComponentError {}

fn check(valid: bool, message: &'static str) -> Result<(), ComponentError> {
    if valid {
        Ok(())
    } else {
        Err(ComponentError(message))
    }
}

pub trait DataComponentBuilder<C> {
    fn build(self) -> Result<C, ComponentError>;
}

pub trait BuildableDataComponent: Sized {
    type Builder: DataComponentBuilder<Self>;
    fn to_builder(&self) -> Self::Builder;
}

macro_rules! component {
    (
        $value:ident, $builder:ident ($($argument:ident: $input:ty),*) {
            copy { $($copy:ident: $plain:ty = $copy_init:expr),* $(,)? }
            borrow { $($borrow:ident: $owned:ty => $view:ty = $borrow_init:expr),* $(,)? }
            optional { $($optional:ident: $some:ty = $option_init:expr),* $(,)? }
            set { $($field:ident: $field_type:ty),* $(,)? }
            validate |$this:ident| $validate:expr
        }
    ) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct $value {
            $($copy: $plain,)*
            $($borrow: $owned,)*
            $($optional: Option<$some>,)*
        }

        impl $value {
            pub fn builder($($argument: $input),*) -> $builder {
                $builder(Self {
                    $($copy: $copy_init,)*
                    $($borrow: $borrow_init,)*
                    $($optional: $option_init,)*
                })
            }

            $(pub fn $copy(&self) -> $plain { self.$copy })*
            $(pub fn $borrow(&self) -> &$view { &self.$borrow })*
            $(pub fn $optional(&self) -> Option<&$some> { self.$optional.as_ref() })*
        }

        #[derive(Clone, Debug)]
        pub struct $builder($value);

        impl $builder {
            $(pub fn $field(mut self, value: $field_type) -> Self {
                self.0.$field = value;
                self
            })*

            pub fn build(self) -> Result<$value, ComponentError> {
                let $this = &self.0;
                $validate?;
                Ok(self.0)
            }
        }

        impl DataComponentBuilder<$value> for $builder {
            fn build(self) -> Result<$value, ComponentError> { self.build() }
        }
    };
}

macro_rules! buildable {
    ($value:ident, $builder:ident) => {
        impl BuildableDataComponent for $value {
            type Builder = $builder;
            fn to_builder(&self) -> $builder {
                $builder(self.clone())
            }
        }
    };
}

macro_rules! append {
    ($builder:ident, $field:ident, $one:ident, $many:ident, $element:ty) => {
        impl $builder {
            #[allow(clippy::should_implement_trait)] // Paper names its collection builder method add.
            pub fn $one(mut self, value: $element) -> Self {
                self.0.$field.push(value);
                self
            }

            pub fn $many(mut self, values: impl IntoIterator<Item = $element>) -> Self {
                self.0.$field.extend(values);
                self
            }
        }
    };
}

macro_rules! list_component {
    ($name:ident, $builder:ident, $field:ident: $item:ty, $one:ident, $many:ident, |$this:ident| $validate:expr) => {
        component! {
            $name, $builder() {
                copy {}
                borrow { $field: Vec<$item> => [$item] = Vec::new() }
                optional {}
                set {}
                validate |$this| $validate
            }
        }
        append!($builder, $field, $one, $many, $item);
        impl $name {
            pub fn new(values: impl IntoIterator<Item = $item>) -> Result<Self, ComponentError> {
                Self::builder().$many(values).build()
            }
        }
    };
}

mod combat;
mod consumable;
mod item;
mod text;

pub use combat::*;
pub use consumable::*;
pub use item::*;
pub use text::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegistryKeySet {
    Keys(Vec<Key>),
    Tag(Key),
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Color(u32);

impl Color {
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(u32::from_be_bytes([255, r, g, b]))
    }

    pub const fn from_argb(argb: u32) -> Self {
        Self(argb)
    }
    pub const fn argb(self) -> u32 {
        self.0
    }
    pub const fn channels(self) -> [u8; 3] {
        let [_, r, g, b] = self.0.to_be_bytes();
        [r, g, b]
    }

    pub const fn opaque(self) -> Self {
        let [r, g, b] = self.channels();
        Self::rgb(r, g, b)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DyeColor {
    White,
    Orange,
    Magenta,
    LightBlue,
    Yellow,
    Lime,
    Pink,
    Gray,
    LightGray,
    Cyan,
    Purple,
    Blue,
    Brown,
    Green,
    Red,
    Black,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ItemRarity {
    Common,
    Uncommon,
    Rare,
    Epic,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum EquipmentSlot {
    Hand,
    OffHand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
    Saddle,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum EquipmentSlotGroup {
    Any,
    MainHand,
    OffHand,
    Hand,
    Feet,
    Legs,
    Chest,
    Head,
    Armor,
    Body,
    Saddle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TriState {
    NotSet,
    True,
    False,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemStack {
    pub item: Key,
    pub count: u32,
    pub components: ComponentValues,
}

impl ItemStack {
    pub fn new(item: Key, count: u32) -> Self {
        Self {
            item,
            count,
            components: ComponentValues::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0 || self.item.as_str() == "minecraft:air"
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockData {
    pub block_type: Key,
    pub properties: BTreeMap<String, String>,
}

fn nonnegative(value: f32) -> bool {
    float_range(value, 0.0, f32::MAX)
}

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn float_range(value: f32, min: f32, max: f32) -> bool {
    !value.is_nan() && !value.total_cmp(&min).is_lt() && !value.total_cmp(&max).is_gt()
}
