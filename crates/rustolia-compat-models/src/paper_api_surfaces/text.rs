//! Adventure-facing text values and context delegation.

use super::Key;
use std::collections::BTreeMap;
use std::io;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Style {
    pub color: Option<TextColor>,
    pub font: Option<Key>,
    pub decorations: BTreeMap<Decoration, bool>,
    pub insertion: Option<String>,
    pub hover_text: Option<Box<Component>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextColor {
    White,
    Yellow,
    Aqua,
    LightPurple,
    DarkPurple,
    Green,
    Red,
    Gray,
    Rgb(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Decoration {
    Bold,
    Italic,
    Underlined,
    Strikethrough,
    Obfuscated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    Translatable {
        key: String,
        arguments: Vec<Component>,
    },
    Keybind(String),
    Score {
        name: String,
        objective: String,
    },
    Selector {
        pattern: String,
        separator: Option<Box<Component>>,
    },
    Nbt {
        path: String,
        source: NbtSource,
        interpret: bool,
        separator: Option<Box<Component>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NbtSource {
    Block(String),
    Entity(String),
    Storage(Key),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub content: Content,
    pub style: Style,
    pub children: Vec<Component>,
}

impl Component {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: Content::Text(text.into()),
            style: Style::default(),
            children: Vec::new(),
        }
    }
    pub fn translatable(key: impl Into<String>, arguments: Vec<Self>) -> Self {
        Self {
            content: Content::Translatable {
                key: key.into(),
                arguments,
            },
            ..Self::default()
        }
    }
    pub fn append(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }
}
impl Default for Component {
    fn default() -> Self {
        Self::text("")
    }
}
impl From<&str> for Component {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}
impl From<String> for Component {
    fn from(text: String) -> Self {
        Self::text(text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filtered<T> {
    pub raw: T,
    pub filtered: Option<T>,
}
impl<T> Filtered<T> {
    pub const fn new(raw: T, filtered: Option<T>) -> Self {
        Self { raw, filtered }
    }
}

pub trait ComponentContext {
    type Sender;
    type Entity;
    fn resolve(
        &self,
        input: &Component,
        sender: Option<&Self::Sender>,
        scoreboard_subject: Option<&Self::Entity>,
        bypass_permissions: bool,
    ) -> io::Result<Component>;
    fn flatten(&self, input: &Component) -> String;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentSerializer {
    PlainText,
    Gson,
    ColorDownsamplingGson,
    LegacySection,
}

/// Supplies the Adventure serializers of the embedding host.
pub trait ComponentSerializers {
    type Error;
    fn serialize(
        &self,
        format: ComponentSerializer,
        component: &Component,
    ) -> Result<String, Self::Error>;
    fn deserialize(
        &self,
        format: ComponentSerializer,
        text: &str,
    ) -> Result<Component, Self::Error>;
}

pub struct PaperComponents;
impl PaperComponents {
    pub fn resolve_with_context<H: ComponentContext>(
        host: &H,
        input: &Component,
        sender: Option<&H::Sender>,
        subject: Option<&H::Entity>,
    ) -> io::Result<Component> {
        host.resolve(input, sender, subject, true)
    }
    pub fn resolve_with_permissions<H: ComponentContext>(
        host: &H,
        input: &Component,
        sender: Option<&H::Sender>,
        subject: Option<&H::Entity>,
        bypass_permissions: bool,
    ) -> io::Result<Component> {
        host.resolve(input, sender, subject, bypass_permissions)
    }
    pub fn flattener<H: ComponentContext>(host: &H) -> impl Fn(&Component) -> String + '_ {
        |component| host.flatten(component)
    }
    pub const fn plain_text_serializer() -> ComponentSerializer {
        ComponentSerializer::PlainText
    }
    pub const fn gson_serializer() -> ComponentSerializer {
        ComponentSerializer::Gson
    }
    pub const fn color_downsampling_gson_serializer() -> ComponentSerializer {
        ComponentSerializer::ColorDownsamplingGson
    }
    pub const fn legacy_section_serializer() -> ComponentSerializer {
        ComponentSerializer::LegacySection
    }
}
