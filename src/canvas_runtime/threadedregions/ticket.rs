//! Canvas's save-all and unload control tickets.

use crate::canvas_vendor_api::api::WorldUnloadResult;
use std::io;
use std::sync::Mutex;

/// Serialized single-ticket slot. The producer retains a rejected ticket.
/// The consumer takes ownership before it invokes any callback.
pub struct TicketHolder<T>(Mutex<Option<T>>);

impl<T> Default for TicketHolder<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

impl<T> TicketHolder<T> {
    pub fn is_present(&self) -> bool {
        super::super::lock(&self.0).is_some()
    }

    pub fn propagate(&self, ticket: T) -> Result<(), T> {
        let mut slot = super::super::lock(&self.0);
        if slot.is_some() {
            return Err(ticket);
        }
        *slot = Some(ticket);
        Ok(())
    }

    pub fn pop(&self) -> Option<T> {
        super::super::lock(&self.0).take()
    }

    pub fn consume_if_present(&self, consume: impl FnOnce(T)) {
        if let Some(ticket) = self.pop() {
            consume(ticket);
        }
    }
}

pub type SaveCallback = Box<dyn FnOnce(io::Result<()>) + Send>;

pub struct SaveAllTicket {
    pub flush: bool,
    pub complete: SaveCallback,
}

pub type UnloadCallback = Box<dyn FnOnce(WorldUnloadResult) + Send>;

pub struct UnloadTicket {
    pub save: bool,
    pub complete: UnloadCallback,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn ticket_is_claimed_once_and_callbacks_can_propagate_the_next_ticket() {
        let holder = TicketHolder::default();
        assert_eq!(holder.propagate(17), Ok(()));
        assert_eq!(holder.propagate(42), Err(42));
        thread::scope(|scope| {
            let first = scope.spawn(|| holder.pop());
            let second = scope.spawn(|| holder.pop());
            let winners: Vec<_> = [first.join().unwrap(), second.join().unwrap()]
                .into_iter()
                .flatten()
                .collect();
            assert_eq!(winners, [17]);
        });
        holder.propagate(3).unwrap();
        holder.consume_if_present(|ticket| {
            assert_eq!(ticket, 3);
            holder.propagate(4).unwrap();
        });
        assert!(holder.is_present());
        assert_eq!(holder.pop(), Some(4));
        assert_eq!(holder.pop(), None);
    }
}
