// SPDX-License-Identifier: GPL-3.0-only
//! Merge registrations across stores in registration order before dispatch.
use crate::{
    ServerBackend,
    abi::events::{Event, EventPriority},
    lifecycle::Instance,
};
use wasmtime::{Result, ensure};

#[derive(Clone, Debug)]
pub struct Subscription<T> {
    pub target: T,
    pub priority: EventPriority,
    pub ignore_cancelled: bool,
    pub handler: u64,
}
pub fn order<T>(listeners: &mut [Subscription<T>]) {
    listeners.sort_by_key(|l| match l.priority {
        EventPriority::Lowest => 0,
        EventPriority::Low => 1,
        EventPriority::Normal => 2,
        EventPriority::High => 3,
        EventPriority::Highest => 4,
        EventPriority::Monitor => 5,
    })
}
impl<B: ServerBackend> Instance<B> {
    /// The backend must additionally validate identity and game-specific fields
    /// before applying the final event to live state.
    pub fn event<T>(&mut self, listener: &Subscription<T>, input: &mut Event) -> Result<()> {
        if listener.ignore_cancelled && input.cancelled {
            return Ok(());
        }
        let edited = self.dispatch(|g, s| g.call_handle_event(s, listener.handler, input))?;
        if !matches!(listener.priority, EventPriority::Monitor) {
            ensure!(
                std::mem::discriminant(&input.data) == std::mem::discriminant(&edited.data),
                "guest changed event type"
            );
            *input = edited;
        }
        Ok(())
    }
}
