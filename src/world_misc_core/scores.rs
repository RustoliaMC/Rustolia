#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerScoreEntry<C = String, F = fn(i32) -> C> {
    pub owner: String,
    pub value: i32,
    pub display: Option<C>,
    pub number_format_override: Option<F>,
}
impl<C: Clone + From<String>, F> PlayerScoreEntry<C, F> {
    pub fn is_hidden(&self) -> bool {
        self.owner.starts_with('#')
    }
    pub fn owner_name(&self) -> C {
        self.display
            .clone()
            .unwrap_or_else(|| self.owner.clone().into())
    }
    pub fn format_value(&self, default: impl FnOnce(i32) -> C) -> C
    where
        F: Fn(i32) -> C,
    {
        if let Some(format) = &self.number_format_override {
            format(self.value)
        } else {
            default(self.value)
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TeamColor {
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
impl TeamColor {
    pub const VALUES: [Self; 16] = [
        Self::Black,
        Self::DarkBlue,
        Self::DarkGreen,
        Self::DarkAqua,
        Self::DarkRed,
        Self::DarkPurple,
        Self::Gold,
        Self::Gray,
        Self::DarkGray,
        Self::Blue,
        Self::Green,
        Self::Aqua,
        Self::Red,
        Self::LightPurple,
        Self::Yellow,
        Self::White,
    ];
    pub fn by_id(id: i32) -> Self {
        Self::VALUES
            .get(id as usize)
            .copied()
            .unwrap_or(Self::Black)
    }
    pub fn by_name(name: &str) -> Option<Self> {
        Self::VALUES.into_iter().find(|color| color.name() == name)
    }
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
    pub fn rgb(self) -> u32 {
        [
            0x000000, 0x0000aa, 0x00aa00, 0x00aaaa, 0xaa0000, 0xaa00aa, 0xffaa00, 0xaaaaaa,
            0x555555, 0x5555ff, 0x55ff55, 0x55ffff, 0xff5555, 0xff55ff, 0xffff55, 0xffffff,
        ][self as usize]
    }
    pub fn display_slot_id(self) -> u8 {
        3 + self as u8
    }
    pub fn display_slot(self) -> String {
        format!("sidebar.team.{}", self.name())
    }
}
