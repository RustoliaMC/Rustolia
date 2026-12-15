use super::{ClickEvent, HoverEvent};
use crate::nbt::Compound;
use std::{fmt, str::FromStr};

const COLORS: [(&str, u32); 16] = [
    ("black", 0x000000),
    ("dark_blue", 0x0000AA),
    ("dark_green", 0x00AA00),
    ("dark_aqua", 0x00AAAA),
    ("dark_red", 0xAA0000),
    ("dark_purple", 0xAA00AA),
    ("gold", 0xFFAA00),
    ("gray", 0xAAAAAA),
    ("dark_gray", 0x555555),
    ("blue", 0x5555FF),
    ("green", 0x55FF55),
    ("aqua", 0x55FFFF),
    ("red", 0xFF5555),
    ("light_purple", 0xFF55FF),
    ("yellow", 0xFFFF55),
    ("white", 0xFFFFFF),
];

#[derive(Clone, Copy, Debug)]
pub struct TextColor {
    rgb: u32,
    name: Option<&'static str>,
}

impl TextColor {
    pub const fn from_rgb(rgb: u32) -> Self {
        Self { rgb, name: None }
    }

    pub const fn rgb(self) -> u32 {
        self.rgb
    }

    pub fn named(name: &str) -> Option<Self> {
        COLORS
            .iter()
            .find(|(key, _)| *key == name)
            .map(|&(name, rgb)| Self {
                rgb,
                name: Some(name),
            })
    }
}

impl PartialEq for TextColor {
    fn eq(&self, other: &Self) -> bool {
        self.rgb == other.rgb
    }
}
impl Eq for TextColor {}

impl FromStr for TextColor {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if let Some(hex) = value.strip_prefix('#') {
            let rgb = i32::from_str_radix(hex, 16).map_err(|_| "invalid hex color")?;
            if (0..=0xFFFFFF).contains(&rgb) {
                return Ok(Self::from_rgb(rgb as u32));
            }
            return Err("color out of range");
        }
        Self::named(value).ok_or("unknown color")
    }
}

impl fmt::Display for TextColor {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name {
            Some(name) => out.write_str(name),
            None => write!(out, "#{:06X}", self.rgb),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontDescription {
    Resource(String),
    AtlasSprite { atlas: String, sprite: String },
    PlayerSprite { profile: Compound, hat: bool },
}

impl Default for FontDescription {
    fn default() -> Self {
        Self::Resource("minecraft:default".into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyFormat {
    Color(TextColor),
    Obfuscated,
    Bold,
    Strikethrough,
    Underlined,
    Italic,
    Reset,
}

impl LegacyFormat {
    pub fn from_code(code: char) -> Option<Self> {
        let code = code.to_ascii_lowercase();
        Some(match code {
            '0'..='9' | 'a'..='f' => {
                let (name, rgb) = COLORS[code.to_digit(16)? as usize];
                Self::Color(TextColor {
                    rgb,
                    name: Some(name),
                })
            }
            'k' => Self::Obfuscated,
            'l' => Self::Bold,
            'm' => Self::Strikethrough,
            'n' => Self::Underlined,
            'o' => Self::Italic,
            'r' => Self::Reset,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub color: Option<TextColor>,
    pub shadow_color: Option<i32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underlined: Option<bool>,
    pub strikethrough: Option<bool>,
    pub obfuscated: Option<bool>,
    pub click_event: Option<ClickEvent>,
    pub hover_event: Option<Box<HoverEvent>>,
    pub insertion: Option<String>,
    pub font: Option<FontDescription>,
}

impl Style {
    pub const EMPTY: Self = Self {
        color: None,
        shadow_color: None,
        bold: None,
        italic: None,
        underlined: None,
        strikethrough: None,
        obfuscated: None,
        click_event: None,
        hover_event: None,
        insertion: None,
        font: None,
    };

    pub fn is_empty(&self) -> bool {
        self == &Self::EMPTY
    }

    pub fn apply_to(&self, parent: &Self) -> Self {
        Self {
            color: self.color.or(parent.color),
            shadow_color: self.shadow_color.or(parent.shadow_color),
            bold: self.bold.or(parent.bold),
            italic: self.italic.or(parent.italic),
            underlined: self.underlined.or(parent.underlined),
            strikethrough: self.strikethrough.or(parent.strikethrough),
            obfuscated: self.obfuscated.or(parent.obfuscated),
            click_event: self
                .click_event
                .as_ref()
                .or(parent.click_event.as_ref())
                .cloned(),
            hover_event: self
                .hover_event
                .as_ref()
                .or(parent.hover_event.as_ref())
                .cloned(),
            insertion: self
                .insertion
                .as_ref()
                .or(parent.insertion.as_ref())
                .cloned(),
            font: self.font.as_ref().or(parent.font.as_ref()).cloned(),
        }
    }

    pub fn with_color(mut self, color: TextColor) -> Self {
        self.color = Some(color);
        self
    }

    pub fn without_shadow(mut self) -> Self {
        self.shadow_color = Some(0);
        self
    }

    pub fn apply_format(mut self, format: LegacyFormat) -> Self {
        match format {
            LegacyFormat::Color(color) => self.color = Some(color),
            LegacyFormat::Obfuscated => self.obfuscated = Some(true),
            LegacyFormat::Bold => self.bold = Some(true),
            LegacyFormat::Strikethrough => self.strikethrough = Some(true),
            LegacyFormat::Underlined => self.underlined = Some(true),
            LegacyFormat::Italic => self.italic = Some(true),
            LegacyFormat::Reset => return Self::EMPTY,
        }
        self
    }

    pub fn apply_formats(mut self, formats: impl IntoIterator<Item = LegacyFormat>) -> Self {
        for format in formats {
            if format == LegacyFormat::Reset {
                return Self::EMPTY;
            }
            self = self.apply_format(format);
        }
        self
    }

    pub fn apply_legacy_format(mut self, format: LegacyFormat) -> Self {
        if matches!(format, LegacyFormat::Color(_)) {
            self.bold = Some(false);
            self.italic = Some(false);
            self.underlined = Some(false);
            self.strikethrough = Some(false);
            self.obfuscated = Some(false);
        }
        self.apply_format(format)
    }
}
