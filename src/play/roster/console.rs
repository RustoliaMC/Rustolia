use super::*;
use crate::nbt::{Tag, write_network};
use std::sync::atomic::{AtomicBool, Ordering};

pub(in crate::play) struct Disconnect {
    pub cause: String,
    pub reason: Vec<u8>,
}

/// A cancellation releases the pending request. Keep the frequent
/// eligibility check lock-free when no disconnect is queued.
#[derive(Default)]
pub(super) struct KickSlot {
    pending: AtomicBool,
    request: Mutex<Option<Arc<Disconnect>>>,
}

impl KickSlot {
    pub(super) fn get(&self) -> Option<Arc<Disconnect>> {
        if !self.pending.load(Ordering::Acquire) {
            return None;
        }
        self.request.lock().unwrap().clone()
    }

    fn set(&self, request: Arc<Disconnect>) -> bool {
        let mut slot = self.request.lock().unwrap();
        if slot.is_some() {
            return false;
        }
        *slot = Some(request);
        self.pending.store(true, Ordering::Release);
        true
    }

    fn cancel(&self) {
        let mut slot = self.request.lock().unwrap();
        *slot = None;
        self.pending.store(false, Ordering::Release);
    }
}

impl PlayerEntities {
    /// Queue an already encoded plugin component for this login only.
    pub fn request_kick(&self, id: i32, reason: Vec<u8>, cause: String) -> bool {
        let Some(peers) = self.peers.upgrade() else {
            return false;
        };
        let peers = peers.lock().unwrap();
        self.peer(&peers, id).is_some_and(|peer| {
            !peer.quitting && peer.kick.set(Arc::new(Disconnect { reason, cause }))
        })
    }

    /// Leave messages are system chat. Only the quitting callback can
    /// emit one and the departing connection never receives a copy.
    pub fn announce_leave(&self, id: i32, mut message: Vec<u8>) {
        let Some(peers) = self.peers.upgrade() else {
            return;
        };
        let peers = peers.lock().unwrap();
        if !self.peer(&peers, id).is_some_and(|peer| peer.quitting) {
            return;
        }
        message.push(0);
        let data: Arc<[u8]> = message.into();
        for (&recipient, peer) in peers.iter() {
            if recipient != id
                && peer.pose.is_some()
                && peer.chat_visibility != ChatVisibility::Hidden
            {
                let _ = peer.announcements.try_send(data.clone());
            }
        }
    }
}

fn component(text: &str) -> io::Result<Vec<u8>> {
    write_network(&Tag::String(text.into()))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

impl LocalServer {
    pub fn say(&self, text: &str) -> io::Result<()> {
        let message = format!("[Server] {text}");
        // Reject oversized NBT before any recipient tries to send it.
        component(&message)?;
        self.roster.announce(None, &message)
    }

    /// Queue a disconnect for this login only, independent of chat backpressure.
    pub fn kick(&self, name: &str, reason: &str) -> io::Result<bool> {
        self.roster.kick_matching(reason, |peer| {
            peer.pose.is_some() && peer.profile.name.eq_ignore_ascii_case(name)
        })
    }
}

impl Roster {
    pub(in crate::play) fn transfer_login(
        &self,
        id: i32,
        uuid: [u8; 16],
        payload: Arc<[u8]>,
    ) -> bool {
        self.peers.lock().unwrap().get(&id).is_some_and(|p| {
            p.profile.id == uuid
                && p.pose.is_some()
                && !p.quitting
                && p.kick.get().is_none()
                && p.command_send
                    .try_send(mailbox::Request::TransferServer(payload))
                    .is_ok()
        })
    }

    pub(in crate::play) fn kick_uuid(&self, uuid: [u8; 16], reason: &str) -> io::Result<bool> {
        // Also cover a login that reserved its slot before the ban was published.
        self.kick_matching_with_cause(reason, "BANNED", |peer| peer.profile.id == uuid)
    }

    pub(in crate::play) fn kick_matching(
        &self,
        reason: &str,
        matches: impl Fn(&Peer) -> bool,
    ) -> io::Result<bool> {
        self.kick_matching_with_cause(reason, "KICKED", matches)
    }

    pub(in crate::play) fn kick_matching_with_cause(
        &self,
        reason: &str,
        cause: &'static str,
        matches: impl Fn(&Peer) -> bool,
    ) -> io::Result<bool> {
        let reason = component(if reason.is_empty() {
            "Kicked by an operator"
        } else {
            reason
        })?;
        let request = Arc::new(Disconnect {
            cause: cause.into(),
            reason,
        });
        let mut kicked = false;
        for peer in self.peers.lock().unwrap().values() {
            if !peer.quitting && matches(peer) && peer.kick.set(request.clone()) {
                kicked = true;
            }
        }
        Ok(kicked)
    }

    pub(super) fn announce(&self, sender: Option<i32>, message: &str) -> io::Result<()> {
        let mut missed = false;
        for (&id, peer) in self.peers.lock().unwrap().iter() {
            if peer.chat_visibility != ChatVisibility::Hidden
                && (Some(id) == sender || peer.pose.is_some())
            {
                // A stalled client must not block the remaining recipients.
                missed |= peer.messages.try_send(message.to_owned()).is_err();
            }
        }
        if missed {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "some players' message queues were full",
            ));
        }
        Ok(())
    }
}

impl Slot {
    pub(in crate::play) fn kick_message(&self) -> Option<Arc<Disconnect>> {
        self.kick.get()
    }

    pub(in crate::play) fn cancel_kick(&self) {
        self.kick.cancel();
    }
}
