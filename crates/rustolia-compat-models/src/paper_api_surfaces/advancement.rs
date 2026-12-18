use super::Key;
use super::text::{Component, TextColor};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Challenge,
    Goal,
    Task,
}
impl Frame {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Challenge => "challenge",
            Self::Goal => "goal",
            Self::Task => "task",
        }
    }
    pub fn by_name(name: &str) -> Option<Self> {
        [Self::Challenge, Self::Goal, Self::Task]
            .into_iter()
            .find(|frame| frame.name() == name)
    }
    pub const fn color(self) -> TextColor {
        match self {
            Self::Challenge => TextColor::DarkPurple,
            Self::Goal | Self::Task => TextColor::Green,
        }
    }
    pub fn translation_key(self) -> String {
        format!("advancements.toast.{}", self.name())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvancementDisplay<I> {
    pub frame: Frame,
    pub title: Component,
    pub description: Component,
    pub icon: I,
    pub show_toast: bool,
    pub announce_to_chat: bool,
    pub hidden: bool,
    pub background_path: Option<Key>,
    pub display_name: Component,
}
