//! `org.bukkit.boss` boss-bar contracts.

/// `BarFlag`: cosmetic flags toggled on a boss bar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarFlag {
    DarkenSky,
    PlayBossMusic,
    CreateFog,
}

/// `BarColor`: the boss-bar fill colour.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarColor {
    Pink,
    Blue,
    Red,
    Green,
    Yellow,
    Purple,
    White,
}

/// `BarStyle`: the segmented style of a boss bar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarStyle {
    Solid,
    Segmented6,
    Segmented10,
    Segmented12,
    Segmented20,
}

/// The observable state of a boss bar (`BossBar`). Player and `Component`
/// details are modelled as text since this subsystem has no server handle.
pub trait BossBar {
    fn title(&self) -> &str;
    fn set_title(&mut self, title: &str);
    fn color(&self) -> BarColor;
    fn set_color(&mut self, color: BarColor);
    fn style(&self) -> BarStyle;
    fn set_style(&mut self, style: BarStyle);
    fn add_flag(&mut self, flag: BarFlag);
    fn remove_flag(&mut self, flag: BarFlag);
    fn has_flag(&self, flag: BarFlag) -> bool;
    fn set_progress(&mut self, progress: f64);
    fn progress(&self) -> f64;
    fn is_visible(&self) -> bool;
    fn set_visible(&mut self, visible: bool);
}

/// `KeyedBossBar`: a [`BossBar`] addressed by a key (`org.bukkit.Keyed`).
pub trait KeyedBossBar: BossBar {
    fn key(&self) -> &str;
}
