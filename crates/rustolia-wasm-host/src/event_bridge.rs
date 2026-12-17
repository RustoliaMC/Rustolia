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
        dispatch(listener, input, |input| {
            self.dispatch(|g, s| g.call_handle_event(s, listener.handler, input))
        })
    }
}

fn dispatch<T>(
    listener: &Subscription<T>,
    input: &mut Event,
    call: impl FnOnce(&Event) -> Result<Event>,
) -> Result<()> {
    if listener.ignore_cancelled && input.cancelled {
        return Ok(());
    }
    let edited = call(input)?;
    if !matches!(listener.priority, EventPriority::Monitor) {
        ensure!(
            std::mem::discriminant(&input.data) == std::mem::discriminant(&edited.data),
            "guest changed event type"
        );
        *input = edited;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::{events::Payload, types::BlockPos};

    #[test]
    fn gameplay_veto_skips_filtered_listeners_and_survives_monitor_edits() -> Result<()> {
        let mut input = Event {
            data: Payload::PlayerInteract(crate::abi::events::Interaction {
                player: (1, 2),
                world: (0, 1),
                pos: BlockPos { x: -1, y: 65, z: 0 },
                action: "right-click-block".into(),
            }),
            cancelled: false,
        };
        let mut listener = Subscription {
            target: (),
            priority: EventPriority::Low,
            ignore_cancelled: false,
            handler: 0,
        };
        dispatch(&listener, &mut input, |input| {
            let mut output = input.clone();
            output.cancelled = true;
            Ok(output)
        })?;
        listener.ignore_cancelled = true;
        dispatch(&listener, &mut input, |_| {
            panic!("cancelled event reached listener")
        })?;
        listener.ignore_cancelled = false;
        listener.priority = EventPriority::Monitor;
        dispatch(&listener, &mut input, |input| {
            let mut output = input.clone();
            output.cancelled = false;
            Ok(output)
        })?;
        assert!(input.cancelled);
        assert!(matches!(input.data, Payload::PlayerInteract(_)));
        Ok(())
    }
}
