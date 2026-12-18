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
/// Flags absent from both style and unset inherit their parent value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Decorations(u8);
impl Decorations {
    pub const BOLD: Self = Self(1 << 0);
    pub const ITALIC: Self = Self(1 << 1);
    pub const UNDERLINED: Self = Self(1 << 2);
    pub const STRIKETHROUGH: Self = Self(1 << 3);
    pub const OBFUSCATED: Self = Self(1 << 4);

    pub const fn bits(self) -> u8 {
        self.0
    }
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & 0b11111)
    }
    pub const fn empty() -> Self {
        Self(0)
    }
    pub const fn contains(self, flags: Self) -> bool {
        self.0 & flags.0 == flags.0
    }
    pub fn set(&mut self, flags: Self, enabled: bool) {
        if enabled {
            self.0 |= flags.0
        } else {
            self.0 &= !flags.0
        }
    }
}
impl std::ops::BitOr for Decorations {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}
#[derive(Clone, Debug)]
pub struct Span {
    pub value: Content,
    pub color: Option<String>,
    pub style: Decorations,
    pub unset: Decorations,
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
            style: Decorations::empty(),
            unset: Decorations::empty(),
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
    pub fn decoration(mut self, flag: Decorations, enabled: bool) -> Self {
        for span in &mut self.0 {
            span.style.set(flag, enabled);
            span.unset.set(flag, !enabled);
        }
        self
    }
    pub fn bold(self) -> Self {
        self.decoration(Decorations::BOLD, true)
    }
    pub fn not_bold(self) -> Self {
        self.decoration(Decorations::BOLD, false)
    }
    pub fn italic(self) -> Self {
        self.decoration(Decorations::ITALIC, true)
    }
    pub fn not_italic(self) -> Self {
        self.decoration(Decorations::ITALIC, false)
    }
    pub fn underlined(self) -> Self {
        self.decoration(Decorations::UNDERLINED, true)
    }
    pub fn not_underlined(self) -> Self {
        self.decoration(Decorations::UNDERLINED, false)
    }
    pub fn strikethrough(self) -> Self {
        self.decoration(Decorations::STRIKETHROUGH, true)
    }
    pub fn not_strikethrough(self) -> Self {
        self.decoration(Decorations::STRIKETHROUGH, false)
    }
    pub fn obfuscated(self) -> Self {
        self.decoration(Decorations::OBFUSCATED, true)
    }
    pub fn not_obfuscated(self) -> Self {
        self.decoration(Decorations::OBFUSCATED, false)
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decorations_override_only_the_selected_flags() {
        let text = Component::text("a")
            .italic()
            .not_italic()
            .not_bold()
            .bold()
            .append(Component::text("b"))
            .not_underlined();
        assert_eq!(text.0[0].style, Decorations::BOLD);
        assert_eq!(
            text.0[0].unset,
            Decorations::ITALIC | Decorations::UNDERLINED
        );
        assert_eq!(text.0[1].style, Decorations::empty());
        assert_eq!(text.0[1].unset, Decorations::UNDERLINED);
    }
}
