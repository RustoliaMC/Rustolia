use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Color(u32);

impl Color {
    pub const fn from_argb(alpha: u8, red: u8, green: u8, blue: u8) -> Self {
        Self(u32::from_be_bytes([alpha, red, green, blue]))
    }

    pub const fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        Self::from_argb(255, red, green, blue)
    }

    pub fn checked_argb(alpha: i32, red: i32, green: i32, blue: i32) -> Option<Self> {
        Some(Self::from_argb(
            alpha.try_into().ok()?,
            red.try_into().ok()?,
            green.try_into().ok()?,
            blue.try_into().ok()?,
        ))
    }

    pub const fn from_packed_argb(value: u32) -> Self {
        Self(value)
    }

    pub const fn from_packed_rgb(value: u32) -> Option<Self> {
        if value <= 0xFF_FFFF {
            Some(Self::rgb_constant(value))
        } else {
            None
        }
    }

    const fn rgb_constant(value: u32) -> Self {
        Self(0xFF00_0000 | value)
    }

    pub const fn from_packed_bgr(value: u32) -> Option<Self> {
        if value > 0xFF_FFFF {
            return None;
        }
        let [_, blue, green, red] = value.to_be_bytes();
        Some(Self::from_rgb(red, green, blue))
    }

    pub const fn as_argb(self) -> u32 {
        self.0
    }
    pub const fn as_rgb(self) -> u32 {
        self.0 & 0xFF_FFFF
    }
    pub const fn as_bgr(self) -> u32 {
        u32::from_be_bytes([0, self.blue(), self.green(), self.red()])
    }
    pub const fn alpha(self) -> u8 {
        self.0.to_be_bytes()[0]
    }
    pub const fn red(self) -> u8 {
        self.0.to_be_bytes()[1]
    }
    pub const fn green(self) -> u8 {
        self.0.to_be_bytes()[2]
    }
    pub const fn blue(self) -> u8 {
        self.0.to_be_bytes()[3]
    }
    pub const fn with_alpha(self, alpha: u8) -> Self {
        Self::from_argb(alpha, self.red(), self.green(), self.blue())
    }
    pub const fn with_red(self, red: u8) -> Self {
        Self::from_argb(self.alpha(), red, self.green(), self.blue())
    }
    pub const fn with_green(self, green: u8) -> Self {
        Self::from_argb(self.alpha(), self.red(), green, self.blue())
    }
    pub const fn with_blue(self, blue: u8) -> Self {
        Self::from_argb(self.alpha(), self.red(), self.green(), blue)
    }

    pub fn mix_colors(self, colors: &[Self]) -> Self {
        self.mix(colors.iter().copied())
    }

    pub fn mix_dyes(self, dyes: &[DyeColor]) -> Self {
        self.mix(dyes.iter().map(|dye| dye.color()))
    }

    fn mix(self, colors: impl ExactSizeIterator<Item = Self>) -> Self {
        let count = colors.len() as u64 + 1;
        let (mut red, mut green, mut blue, mut maximum) = (0_u64, 0_u64, 0_u64, 0_u64);
        for color in std::iter::once(self).chain(colors) {
            red += u64::from(color.red());
            green += u64::from(color.green());
            blue += u64::from(color.blue());
            maximum += u64::from(color.red().max(color.green()).max(color.blue()));
        }
        let [red, green, blue, maximum] =
            [red, green, blue, maximum].map(|sum| (sum / count) as f32);
        let gain = maximum / red.max(green).max(blue);
        Self::from_rgb(
            (red * gain) as u8,
            (green * gain) as u8,
            (blue * gain) as u8,
        )
    }

    pub fn serialize(self) -> BTreeMap<String, i32> {
        [
            ("ALPHA", self.alpha()),
            ("RED", self.red()),
            ("GREEN", self.green()),
            ("BLUE", self.blue()),
        ]
        .map(|(key, value)| (key.to_owned(), i32::from(value)))
        .into()
    }

    pub fn deserialize(fields: &BTreeMap<String, i32>) -> Option<Self> {
        Self::checked_argb(
            *fields.get("ALPHA").unwrap_or(&255),
            *fields.get("RED")?,
            *fields.get("GREEN")?,
            *fields.get("BLUE")?,
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FireworkType {
    Ball,
    BallLarge,
    Star,
    Burst,
    Creeper,
}

impl FireworkType {
    pub const fn translation_key(self) -> &'static str {
        match self {
            Self::Ball => "item.minecraft.firework_star.shape.small_ball",
            Self::BallLarge => "item.minecraft.firework_star.shape.large_ball",
            Self::Star => "item.minecraft.firework_star.shape.star",
            Self::Burst => "item.minecraft.firework_star.shape.burst",
            Self::Creeper => "item.minecraft.firework_star.shape.creeper",
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct FireworkEffect {
    pub flicker: bool,
    pub trail: bool,
    pub kind: FireworkType,
    colors: Vec<Color>,
    pub fade_colors: Vec<Color>,
}

impl FireworkEffect {
    pub fn builder() -> FireworkBuilder {
        FireworkBuilder::default()
    }
    pub fn colors(&self) -> &[Color] {
        &self.colors
    }
}

#[derive(Clone, Debug)]
pub struct FireworkBuilder(FireworkEffect);

impl Default for FireworkBuilder {
    fn default() -> Self {
        Self(FireworkEffect {
            flicker: false,
            trail: false,
            kind: FireworkType::Ball,
            colors: Vec::new(),
            fade_colors: Vec::new(),
        })
    }
}

impl FireworkBuilder {
    pub fn kind(mut self, kind: FireworkType) -> Self {
        self.0.kind = kind;
        self
    }
    pub fn flicker(mut self, flicker: bool) -> Self {
        self.0.flicker = flicker;
        self
    }
    pub fn trail(mut self, trail: bool) -> Self {
        self.0.trail = trail;
        self
    }
    pub fn colors(mut self, colors: impl IntoIterator<Item = Color>) -> Self {
        self.0.colors.extend(colors);
        self
    }
    pub fn fade_colors(mut self, colors: impl IntoIterator<Item = Color>) -> Self {
        self.0.fade_colors.extend(colors);
        self
    }
    pub fn build(self) -> Option<FireworkEffect> {
        (!self.0.colors.is_empty()).then_some(self.0)
    }
}

impl Color {
    pub const WHITE: Self = Self::rgb_constant(0xFFFFFF);
    pub const SILVER: Self = Self::rgb_constant(0xC0C0C0);
    pub const GRAY: Self = Self::rgb_constant(0x808080);
    pub const BLACK: Self = Self::rgb_constant(0x000000);
    pub const RED: Self = Self::rgb_constant(0xFF0000);
    pub const MAROON: Self = Self::rgb_constant(0x800000);
    pub const YELLOW: Self = Self::rgb_constant(0xFFFF00);
    pub const OLIVE: Self = Self::rgb_constant(0x808000);
    pub const LIME: Self = Self::rgb_constant(0x00FF00);
    pub const GREEN: Self = Self::rgb_constant(0x008000);
    pub const AQUA: Self = Self::rgb_constant(0x00FFFF);
    pub const TEAL: Self = Self::rgb_constant(0x008080);
    pub const BLUE: Self = Self::rgb_constant(0x0000FF);
    pub const NAVY: Self = Self::rgb_constant(0x000080);
    pub const FUCHSIA: Self = Self::rgb_constant(0xFF00FF);
    pub const PURPLE: Self = Self::rgb_constant(0x800080);
    pub const ORANGE: Self = Self::rgb_constant(0xFFA500);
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

impl DyeColor {
    pub const ALL: [Self; 16] = [
        Self::White,
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];
    pub const fn color(self) -> Color {
        Color::rgb_constant(
            [
                0xF9FFFE, 0xF9801D, 0xC74EBD, 0x3AB3DA, 0xFED83D, 0x80C71F, 0xF38BAA, 0x474F52,
                0x9D9D97, 0x169C9C, 0x8932B8, 0x3C44AA, 0x835432, 0x5E7C16, 0xB02E26, 0x1D1D21,
            ][self as usize],
        )
    }
    pub const fn firework_color(self) -> Color {
        Color::rgb_constant(
            [
                0xF0F0F0, 0xEB8844, 0xC354CD, 0x6689D3, 0xDECF2A, 0x41CD34, 0xD88198, 0x434343,
                0xABABAB, 0x287697, 0x7B2FBE, 0x253192, 0x51301A, 0x3B511A, 0xB3312C, 0x1E1B1B,
            ][self as usize],
        )
    }

    pub const fn wool_data(self) -> u8 {
        self as u8
    }
    pub const fn dye_data(self) -> u8 {
        15 - self.wool_data()
    }
    pub fn by_wool_data(data: u8) -> Option<Self> {
        Self::ALL.get(usize::from(data)).copied()
    }
    pub fn by_dye_data(data: u8) -> Option<Self> {
        Self::by_wool_data(15_u8.checked_sub(data)?)
    }
    pub fn by_color(color: Color) -> Option<Self> {
        Self::ALL.into_iter().find(|dye| dye.color() == color)
    }
    pub fn by_firework_color(color: Color) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|dye| dye.firework_color() == color)
    }
}
