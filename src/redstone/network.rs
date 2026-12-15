use super::*;
use std::cell::Cell;

impl Signals<'_> {
    // Missing chunks are unknown, including when a direct input lies
    // behind a conductor. Never turn an absent read into a falling edge.
    pub(super) fn checked<T>(&self, calculate: impl FnOnce(&Signals<'_>) -> T) -> Option<T> {
        let missing = Cell::new(false);
        let read = |p| {
            let id = (self.read)(p);
            if id.is_none() {
                missing.set(true);
            }
            id
        };
        let answer = calculate(&Signals {
            read: &read,
            analog: &AnalogInputs {
                block: &|p| {
                    let value = self.analog.block(p);
                    if value.is_none() {
                        missing.set(true);
                    }
                    value
                },
                frame: &|p, face| self.analog.frame(p, face),
                openers: &|p| self.analog.openers(p),
                playing: &|p| {
                    let value = self.analog.playing(p);
                    if value.is_none() {
                        missing.set(true);
                    }
                    value
                },
            },
            ..*self
        });
        (!missing.get()).then_some(answer)
    }

    pub(super) fn door_powered(&self, pos: Pos, other: Pos) -> Option<bool> {
        self.checked(|v| v.best(pos, true) > 0 || v.best(other, true) > 0)
    }

    pub(crate) fn powered_at(&self, pos: Pos) -> Option<bool> {
        self.checked(|v| v.best(pos, true) > 0)
    }
}
