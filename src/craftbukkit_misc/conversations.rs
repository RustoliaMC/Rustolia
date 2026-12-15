use std::collections::VecDeque;

pub trait Conversation {
    type Error;
    fn id(&self) -> u64;
    fn modal(&self) -> bool;
    fn begin(&mut self);
    fn output_next_prompt(&mut self);
    fn abandon(&mut self, manually: bool) -> Result<(), Self::Error>;
    fn accept_input(&mut self, input: &str) -> Result<(), Self::Error>;
}

pub struct ConversationTracker<C>(VecDeque<C>);

impl<C> Default for ConversationTracker<C> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<C: Conversation> ConversationTracker<C> {
    pub fn begin(&mut self, conversation: C) -> bool {
        if !self.0.iter().any(|entry| entry.id() == conversation.id()) {
            self.0.push_back(conversation);
            if self.0.len() == 1
                && let Some(first) = self.0.front_mut()
            {
                first.begin();
                first.output_next_prompt();
            }
        }
        true
    }
    pub fn abandon(&mut self, id: u64, manually: bool) -> Result<(), C::Error> {
        if self.0.front().is_some_and(|entry| entry.id() == id)
            && let Some(active) = self.0.front_mut()
        {
            active.abandon(manually)?;
        }
        self.0.retain(|entry| entry.id() != id);
        if let Some(active) = self.0.front_mut() {
            active.output_next_prompt();
        }
        Ok(())
    }
    pub fn abandon_all(&mut self) -> Vec<C::Error> {
        std::mem::take(&mut self.0)
            .into_iter()
            .filter_map(|mut entry| entry.abandon(true).err())
            .collect()
    }
    pub fn accept_input(&mut self, input: &str) -> Result<(), C::Error> {
        self.0
            .front_mut()
            .map_or(Ok(()), |entry| entry.accept_input(input))
    }
    pub fn is_conversing(&self) -> bool {
        !self.0.is_empty()
    }
    pub fn is_modal(&self) -> bool {
        self.0.front().is_some_and(C::modal)
    }
}
