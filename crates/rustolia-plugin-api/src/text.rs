// SPDX-License-Identifier: GPL-3.0-only
#[derive(Clone, Copy, Debug)]
pub enum NamedTextColor {
    Black,
    DarkBlue,
    DarkGreen,
    DarkAqua,
    DarkRed,
    DarkPurple,
    Gold,
    Gray,
    DarkGray,
    Blue,
    Green,
    Aqua,
    Red,
    LightPurple,
    Yellow,
    White,
}
impl NamedTextColor {
    pub fn name(self) -> &'static str {
        [
            "black",
            "dark_blue",
            "dark_green",
            "dark_aqua",
            "dark_red",
            "dark_purple",
            "gold",
            "gray",
            "dark_gray",
            "blue",
            "green",
            "aqua",
            "red",
            "light_purple",
            "yellow",
            "white",
        ][self as usize]
    }
}
#[derive(Clone, Debug)]
pub enum Content {
    Plain(String),
    Translatable(String, Vec<String>),
}
#[derive(Clone, Debug)]
pub enum Click {
    OpenUrl(String),
    RunCommand(String),
    SuggestCommand(String),
    Copy(String),
}
#[derive(Clone, Debug)]
pub enum Hover {
    ShowText(String),
    ShowItem(String),
    ShowEntity(String),
}
#[derive(Clone, Debug)]
pub struct Span {
    pub value: Content,
    pub color: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underlined: bool,
    pub strikethrough: bool,
    pub obfuscated: bool,
    pub click: Option<Click>,
    pub hover: Option<Hover>,
}
#[derive(Clone, Debug, Default)]
pub struct Component(pub Vec<Span>);
impl Component {
    pub fn text(text: impl Into<String>) -> Self {
        Self(vec![Span {
            value: Content::Plain(text.into()),
            color: None,
            bold: false,
            italic: false,
            underlined: false,
            strikethrough: false,
            obfuscated: false,
            click: None,
            hover: None,
        }])
    }
    pub fn color(mut self, color: NamedTextColor) -> Self {
        for span in &mut self.0 {
            span.color = Some(color.name().into())
        }
        self
    }
    pub fn bold(mut self) -> Self {
        for span in &mut self.0 {
            span.bold = true
        }
        self
    }
    pub fn italic(mut self) -> Self {
        for span in &mut self.0 {
            span.italic = true
        }
        self
    }
    pub fn append(mut self, other: Self) -> Self {
        self.0.extend(other.0);
        self
    }
}

impl Component {
    /// Parse MiniMessage markup using the host parser.
    pub fn from_mini_message(ctx: &crate::PluginContext, input: &str) -> crate::Result<Self> {
        ctx.from_mini_message(input)
    }
    /// Parse a JSON text component using the host parser.
    pub fn from_json(ctx: &crate::PluginContext, input: &str) -> crate::Result<Self> {
        ctx.from_json(input)
    }
    pub fn to_mini_message(&self, ctx: &crate::PluginContext) -> crate::Result<String> {
        ctx.to_mini_message(self)
    }
    pub fn to_json(&self, ctx: &crate::PluginContext) -> crate::Result<String> {
        ctx.to_json(self)
    }
}
