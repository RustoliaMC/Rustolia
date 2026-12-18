//! Item and plain-message dialog bodies.

use super::super::super::{Key, Result, TypedKey, types};
use super::{Component, DEFAULT_MESSAGE_WIDTH, fields, range};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum DialogBody {
    Item(ItemDialogBody),
    PlainMessage(PlainMessageDialogBody),
}

/// An item stack supplied by the host, with encoded data components.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemStack {
    pub item_type: TypedKey<types::ItemType>,
    pub amount: i32,
    pub components: BTreeMap<Key, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlainMessageDialogBody {
    pub contents: Component,
    width: i32,
}

impl PlainMessageDialogBody {
    pub fn new(contents: Component) -> Self {
        Self {
            contents,
            width: DEFAULT_MESSAGE_WIDTH,
        }
    }

    pub fn with_width(contents: Component, width: i32) -> Result<Self> {
        range(width, 1, 1024, "width")?;
        Ok(Self { contents, width })
    }

    pub fn width(&self) -> i32 {
        self.width
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemDialogBody {
    pub item: ItemStack,
    pub description: Option<PlainMessageDialogBody>,
    pub show_decorations: bool,
    pub show_tooltip: bool,
    width: i32,
    height: i32,
}

impl ItemDialogBody {
    pub fn builder(item: ItemStack) -> ItemDialogBodyBuilder {
        ItemDialogBodyBuilder(Self {
            item,
            description: None,
            show_decorations: true,
            show_tooltip: true,
            width: 16,
            height: 16,
        })
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }
}

pub struct ItemDialogBodyBuilder(ItemDialogBody);

impl ItemDialogBodyBuilder {
    fields!(description: Option<PlainMessageDialogBody>, show_decorations: bool, show_tooltip: bool);

    pub fn width(mut self, width: i32) -> Result<Self> {
        range(width, 1, 256, "width")?;
        self.0.width = width;
        Ok(self)
    }

    pub fn height(mut self, height: i32) -> Result<Self> {
        range(height, 1, 256, "height")?;
        self.0.height = height;
        Ok(self)
    }

    pub fn build(self) -> ItemDialogBody {
        self.0
    }
}
