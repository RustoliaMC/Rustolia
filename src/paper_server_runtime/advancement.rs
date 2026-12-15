use super::Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Task,
    Challenge,
    Goal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperAdvancementDisplay<C, I> {
    pub title: C,
    pub description: C,
    pub icon: I,
    pub frame: Frame,
    pub show_toast: bool,
    pub announce_to_chat: bool,
    pub hidden: bool,
    pub background: Option<Key>,
}

impl<C, I> PaperAdvancementDisplay<C, I> {
    pub fn display_name(&self, decorate: impl FnOnce(Frame, &C, &C) -> C) -> C {
        decorate(self.frame, &self.title, &self.description)
    }
}
