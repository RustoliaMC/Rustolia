//! CraftEntity.teleportAsync. A plugin must be able to request a move on
//! its own player from the owning tick, without waiting on the connection.
use super::{Player, Request, Session, io, mpsc};
use crate::level::BuiltinDimension;
use crate::play::{PlayerLocation, TeleportCause};

pub(in crate::play) struct Teleport {
    to: BuiltinDimension,
    location: PlayerLocation,
    cause: TeleportCause,
    completion: Option<Box<dyn FnOnce(bool) + Send>>,
}

impl Teleport {
    pub(in crate::play) fn enqueue(
        sender: &mpsc::SyncSender<Request>,
        to: BuiltinDimension,
        location: PlayerLocation,
        cause: TeleportCause,
        completion: Box<dyn FnOnce(bool) + Send>,
    ) -> bool {
        let request = Self {
            to,
            location,
            cause,
            completion: Some(completion),
        };
        match sender.try_send(Request::Teleport(request)) {
            Ok(()) => true,
            Err(
                mpsc::TrySendError::Full(Request::Teleport(mut request))
                | mpsc::TrySendError::Disconnected(Request::Teleport(mut request)),
            ) => {
                // The launcher still owns the future when enqueue fails.
                drop(request.completion.take());
                false
            }
            Err(_) => unreachable!(),
        }
    }

    pub(super) fn apply(
        mut self,
        player: &mut Player,
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let origin = session.world.dimension();
        let from = player.pose.into();
        let cause = self.cause;
        let accepted = player.confirmed.is_some()
            && !player.waiting
            && !player.dead()
            && player.sleeping_pos().is_none()
            && player.ride.is_none()
            && player.controlled_teleport_to(session, self.to, self.location, cause)?;
        if accepted {
            session.recenter(player.pose.chunk())?;
            session.publish(player);
        }
        session.slot.on_owner(&session.world.live, move || {
            if let Some(complete) = self.completion.take() {
                complete(accepted);
            }
        })?;
        if accepted {
            // Canvas runs teleportComplete before EntityPostTeleportAsyncEvent.
            player.post_teleport(session, origin, from, player.pose.into(), cause)?;
        }
        Ok(())
    }
}

impl Drop for Teleport {
    fn drop(&mut self) {
        // Covers a closed mailbox, a failing connection and a retired owner.
        if let Some(complete) = self.completion.take() {
            complete(false);
        }
    }
}
