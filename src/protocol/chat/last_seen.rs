//! Acknowledgements are independent of the 128-entry wire compression
//! cache. They refer to a moving window over the packets actually sent.
use super::{Message, Signature, invalid, put_varint, varint};
use std::collections::VecDeque;
use std::io;

const WINDOW: usize = 20;
const CACHE: usize = 128;

struct Entry {
    signature: Signature,
    pending: bool,
}

pub(crate) struct Acknowledgment {
    offset: usize,
    bits: u32,
    checksum: u8,
}

impl Acknowledgment {
    pub(super) fn read(mut data: &[u8]) -> io::Result<Self> {
        let offset = varint(&mut data, 5)? as usize;
        let [a, b, c, checksum] = *data else {
            return Err(invalid("bad chat acknowledgment"));
        };
        Ok(Self {
            offset,
            bits: u32::from_le_bytes([a, b, c, 0]),
            checksum,
        })
    }
}

pub(crate) struct LastSeen {
    tracked: VecDeque<Option<Entry>>,
    last: Option<Signature>,
    cache: Vec<Signature>,
    global_index: u32,
}

impl Default for LastSeen {
    fn default() -> Self {
        Self {
            tracked: (0..WINDOW).map(|_| None).collect(),
            last: None,
            cache: Vec::new(),
            global_index: 0,
        }
    }
}

impl LastSeen {
    pub(crate) fn offset(&mut self, count: u32) -> bool {
        if count as usize > self.tracked.len() - WINDOW {
            return false;
        }
        self.tracked.drain(..count as usize);
        true
    }

    pub(crate) fn acknowledge(&mut self, update: &Acknowledgment) -> Option<Vec<Signature>> {
        let Acknowledgment {
            offset,
            bits,
            checksum,
        } = *update;
        if offset > self.tracked.len() - WINDOW || bits >> WINDOW != 0 {
            return None;
        }
        let mut seen = Vec::with_capacity(bits.count_ones() as usize);
        let mut hash = 1u8;
        for (i, slot) in self.tracked.iter().skip(offset).take(WINDOW).enumerate() {
            if bits & (1 << i) != 0 {
                let entry = slot.as_ref()?;
                // Only the low byte of Arrays.hashCode(byte[]) survives.
                let signature_hash = entry
                    .signature
                    .iter()
                    .fold(1u8, |h, b| h.wrapping_mul(31).wrapping_add(*b));
                hash = hash.wrapping_mul(31).wrapping_add(signature_hash);
                seen.push(entry.signature.clone());
            } else if slot.as_ref().is_some_and(|entry| !entry.pending) {
                return None;
            }
        }
        if checksum != 0 && checksum != hash.max(1) {
            return None;
        }

        self.tracked.drain(..offset);
        for (i, slot) in self.tracked.iter_mut().take(WINDOW).enumerate() {
            if bits & (1 << i) == 0 {
                *slot = None;
            } else if let Some(entry) = slot {
                entry.pending = false;
            }
        }
        Some(seen)
    }

    pub(super) fn start(&self, out: &mut Vec<u8>) {
        put_varint(out, self.global_index as usize);
    }

    pub(super) fn pack(&self, out: &mut Vec<u8>, seen: &[Signature]) {
        put_varint(out, seen.len());
        for signature in seen {
            if let Some(id) = self.cache.iter().position(|cached| cached == signature) {
                put_varint(out, id + 1);
            } else {
                out.push(0);
                out.extend_from_slice(signature.as_ref());
            }
        }
    }

    /// Call only after enqueueing the corresponding ClientboundPlayerChatPacket.
    pub(crate) fn sent(&mut self, message: &Message) -> bool {
        self.global_index = self.global_index.wrapping_add(1);
        let Some(signature) = &message.signature else {
            return true;
        };
        // Vanilla pushes the new signature, then newest-to-oldest seen
        // entries, then undisturbed older cache entries in their old order.
        let mut next = Vec::with_capacity(CACHE);
        next.push(signature.clone());
        next.extend(message.seen.iter().rev().cloned());
        let fresh = next.len();
        for old in self.cache.drain(..) {
            if next.len() == CACHE {
                break;
            }
            if !next[..fresh].contains(&old) {
                next.push(old);
            }
        }
        self.cache = next;
        if self.last.as_ref() != Some(signature) {
            self.last = Some(signature.clone());
            self.tracked.push_back(Some(Entry {
                signature: signature.clone(),
                pending: true,
            }));
        }
        self.tracked.len() <= 4096
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn bad_checksum_preserves_offset_and_pending_entries() {
        let mut last_seen = LastSeen::default();
        let first = Arc::new([0; 256]);
        let second = Arc::new([1; 256]);
        for signature in [&first, &second] {
            let mut message = Message::unsigned([0; 16], "message");
            message.signature = Some(signature.clone());
            assert!(last_seen.sent(&message));
        }

        // This update would clear the first entry and acknowledge the second.
        let bad = Acknowledgment::read(&[2, 0, 0, 8, 2]).unwrap();
        assert!(last_seen.acknowledge(&bad).is_none());

        // A different retry can still acknowledge the first and skip the second.
        // For this signature Arrays.hashCode(signature) == 1 in the low byte.
        let retry = Acknowledgment::read(&[2, 0, 0, 4, 32]).unwrap();
        assert_eq!(last_seen.acknowledge(&retry), Some(vec![first]));
        let clear = Acknowledgment::read(&[0, 0, 0, 0, 1]).unwrap();
        assert!(last_seen.acknowledge(&clear).is_none());
    }
}
