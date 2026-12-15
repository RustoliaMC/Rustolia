//! A connection may time out while an owner is still preparing a drop or
//! running an event. Only a waiter that can receive the result may exchange
//! inventory contents for ground state.
use super::*;
use crate::entity::EntityHandle;

enum Delivery<T> {
    Waiting,
    Committed(T),
    Closed,
}

pub(in crate::play::world) struct Claim<T> {
    delivery: Mutex<Delivery<T>>,
    player: Option<(EntityHandle, ChunkPos)>,
}

impl<T> Claim<T> {
    pub(super) fn new(player: Option<(EntityHandle, ChunkPos)>) -> Self {
        Self {
            delivery: Mutex::new(Delivery::Waiting),
            player,
        }
    }

    // Lock order is delivery -> player queue -> ground. Never enter Java or
    // dispatch another job while holding any of them.
    fn while_current<R>(&self, action: impl FnOnce() -> io::Result<R>) -> io::Result<R> {
        let Some((handle, center)) = &self.player else {
            return action();
        };
        handle
            .while_attached(*center, action)
            .ok_or_else(|| invalid("player no longer attached to this owner"))?
    }

    pub(in crate::play::world) fn commit(
        &self,
        action: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<()> {
        let mut delivery = self.delivery.lock().unwrap();
        if !matches!(*delivery, Delivery::Waiting) {
            return Err(invalid("ground request is no longer pending"));
        }
        *delivery = Delivery::Committed(self.while_current(action)?);
        Ok(())
    }

    pub(in crate::play::world) fn respond(&self, value: T) -> io::Result<()> {
        self.commit(|| Ok(value))
    }

    pub(super) fn finish(&self, status: io::Result<()>) -> io::Result<T> {
        // Resolve the race with World::dispatch timing out. Once committed,
        // return the matching inventory even if the channel timed out first.
        match std::mem::replace(&mut *self.delivery.lock().unwrap(), Delivery::Closed) {
            Delivery::Committed(value) => Ok(value),
            _ => {
                status?;
                Err(invalid("missing ground result"))
            }
        }
    }
}

impl World {
    pub(in crate::play::world) fn ground_call<T: Send + 'static>(
        &self,
        view: &View,
        slot: Option<&roster::Slot>,
        action: impl FnOnce(&Ground, &mut Chunks, &Claim<T>) -> io::Result<()> + Send + 'static,
    ) -> io::Result<T> {
        let center = view.center;
        let claim = Arc::new(Claim::new(slot.map(|s| (s.entity_handle(), center))));
        claim.while_current(|| Ok(()))?;
        let owner = claim.clone();
        let ground = self.ground.clone();
        let status = self.call(center, move |chunks| {
            owner.while_current(|| Ok(()))?;
            action(ground.get().unwrap(), chunks, &owner)
        });
        claim.finish(status.flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_out_ground_request_cancels_late_commit_or_recovers_its_receipt() {
        let timeout = || Err(io::ErrorKind::TimedOut.into());
        let late = Claim::<u8>::new(None);
        assert_eq!(
            late.finish(timeout()).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert!(late.commit(|| panic!("abandoned mutation")).is_err());

        let committed = Claim::new(None);
        committed.respond(13).unwrap();
        assert!(committed.respond(27).is_err());
        assert_eq!(committed.finish(timeout()).unwrap(), 13);
        assert!(committed.finish(Ok(())).is_err());
    }
}
