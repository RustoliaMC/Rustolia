use crate::commands::view::{IconEdit, resource};
use crate::nbt::{Compound, Tag};
use std::{io, sync::Arc};

#[derive(Default, Clone, Debug, Eq, PartialEq)]
pub(crate) struct Icon {
    style: Option<Arc<str>>,
    pub color: Option<i32>,
    // Commands explicitly disconnect and reconnect even on repeated edits.
    pub revision: u64,
    pub opaque: bool,
}

impl Icon {
    pub const DEFAULT: &'static str = "minecraft:default";

    pub fn style(&self) -> &str {
        self.style.as_deref().unwrap_or(Self::DEFAULT)
    }

    fn set_style(&mut self, style: Option<&str>) {
        self.style = style.filter(|&s| s != Self::DEFAULT).map(Arc::from);
    }

    pub fn apply(&mut self, edit: &IconEdit) {
        match edit {
            IconEdit::Style(style) => self.set_style(style.as_deref()),
            IconEdit::Color(color) => {
                self.color = color.map(|i| crate::commands::view::RGB[i as usize] as i32)
            }
            IconEdit::Hex(value) => self.color = Some(*value),
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn load(root: &Compound) -> io::Result<Self> {
        let mut icon = Self::default();
        let Some(value) = root.get("locator_bar_icon") else {
            return Ok(icon);
        };
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "unsupported locator bar icon");
        let Tag::Compound(data) = value else {
            return Err(invalid());
        };
        let Some(Tag::String(style)) = data.get("style") else {
            return Err(invalid());
        };
        let style = resource(&style.to_string_lossy()).ok_or_else(invalid)?;
        icon.set_style(Some(&style));
        icon.color = match data.get("color") {
            None => None,
            Some(&Tag::Int(rgb)) => Some(rgb),
            Some(Tag::List(rgb)) if rgb.len() == 3 => {
                let mut value = 0xffu32;
                for component in rgb {
                    let &Tag::Float(bits) = component else {
                        return Err(invalid());
                    };
                    let n = f32::from_bits(bits);
                    if !(0.0..=1.0).contains(&n) {
                        return Err(invalid());
                    }
                    value = (value << 8) | ((n * 255.) as u32);
                }
                Some(value as i32)
            }
            _ => return Err(invalid()),
        };
        if data.len() != 1 + usize::from(icon.color.is_some()) {
            return Err(invalid());
        }
        Ok(icon)
    }

    pub fn save(&self, root: &mut Compound) {
        if self.opaque {
            return;
        }
        if self.style.is_none() && self.color.is_none() {
            root.remove("locator_bar_icon");
            return;
        }
        let mut data = Compound::new();
        data.insert("style", Tag::String(self.style().into()));
        if let Some(value) = self.color {
            data.insert("color", Tag::Int(value));
        }
        root.insert("locator_bar_icon", Tag::Compound(data));
    }
}
