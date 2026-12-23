use super::*;
use crate::protocol::{Packet, custom};
use std::collections::{HashMap, VecDeque};
impl PlayerEntities {
    pub fn set_packet_interceptor(
        &self,
        id: i32,
        enabled: bool,
        handler: impl Fn(bool, Packet) -> Option<Packet> + Send + Sync + 'static,
    ) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        channels.lock().unwrap().interceptor.set(enabled, handler);
        true
    }
}

type ResourcePackPush = ([u8; 16], String, String, bool, Option<Vec<u8>>);

enum Delivery {
    Scoreboard(bool),
    ScoreThrough(u64),
    Packet(Packet),
    Virtual(Packet),
    VirtualBundle(Vec<Packet>),
    Blocks(BuiltinDimension, Vec<Packet>),
    Bundle(Vec<Packet>),
}

#[derive(Default)]
pub(in crate::play) struct Channels {
    private_board: bool,
    brand: Option<String>,
    interceptor: Arc<game::PacketInterceptor>,
    pub(super) compass: Option<[i32; 3]>,
    pub(super) compass_pending: bool,
    pack_status: Option<u8>,
    cookies: HashMap<String, usize>,
    queries: Vec<TagQuery>,
    pending: usize,
    outbox: VecDeque<(Delivery, usize)>,
    bytes: usize,
}

impl Channels {
    pub(super) fn enqueue(&mut self, packet: Packet) -> bool {
        let bytes = packet.payload.len();
        self.push(Delivery::Packet(packet), bytes)
    }

    pub(super) fn enqueue_blocks(
        &mut self,
        dimension: BuiltinDimension,
        packets: Vec<Packet>,
    ) -> bool {
        let bytes = packets.iter().map(|packet| packet.payload.len()).sum();
        self.push(Delivery::Blocks(dimension, packets), bytes)
    }

    // A plugin callback can run on the draining thread. Never block it waiting
    // for itself. Keep overflow in the same FIFO and retry on later passes.
    pub(super) fn reliable(&mut self, packet: Packet) -> bool {
        let bytes = packet.payload.len();
        if self.outbox.len() >= 65536 || self.bytes + bytes > 32 * 1024 * 1024 {
            return false;
        }
        self.bytes += bytes;
        self.outbox.push_back((Delivery::Packet(packet), bytes));
        true
    }

    fn drain_window(&mut self) -> Vec<Delivery> {
        let mut ready = Vec::new();
        let mut budget = 1024 * 1024usize;
        while let Some(&(_, size)) = self.outbox.front() {
            if ready.len() == 256 || (!ready.is_empty() && size > budget) {
                break;
            }
            budget = budget.saturating_sub(size);
            self.bytes -= size;
            ready.push(self.outbox.pop_front().unwrap().0);
        }
        ready
    }

    fn push(&mut self, delivery: Delivery, bytes: usize) -> bool {
        if self.outbox.len() >= 256 || self.bytes + bytes > 4 * 1024 * 1024 {
            return false;
        }
        self.bytes += bytes;
        self.outbox.push_back((delivery, bytes));
        true
    }
}

impl PlayerEntities {
    pub(super) fn channels(&self, id: i32) -> Option<Arc<Mutex<Channels>>> {
        let peers = self.peers.upgrade()?;
        let peers = peers.lock().unwrap();
        let player = peers.get(&id)?;
        (!player.quitting && player.kick.get().is_none()).then(|| player.channels.clone())
    }
    /// Keep the native cursor transition in the same FIFO as private board
    /// teardown and replay, including when a burst spans multiple drains.
    pub fn assign_scoreboard(&self, id: i32, private: bool) -> bool {
        let Some(channels) = self.channels(id) else { return false };
        let mut channels = channels.lock().unwrap();
        if channels.outbox.len() >= 65536 {
            return false;
        }
        channels.outbox.push_back((Delivery::Scoreboard(private), 0));
        channels.private_board = private;
        true
    }

    pub fn queue_scoreboard(&self, end: u64) {
        let Some(peers) = self.peers.upgrade() else { return };
        let viewers: Vec<_> = peers.lock().unwrap().values()
            .filter(|p| !p.quitting)
            .map(|p| p.channels.clone())
            .collect();
        for viewer in viewers {
            let mut channels = viewer.lock().unwrap();
            if channels.private_board {
                continue;
            }
            // Consecutive edits can share a journal boundary. If the queue
            // is full the ordinary tick still catches up from this cursor.
            if let Some((Delivery::ScoreThrough(previous), _)) = channels.outbox.back_mut() {
                *previous = end;
            } else if channels.outbox.len() < 65536 {
                channels.outbox.push_back((Delivery::ScoreThrough(end), 0));
            }
        }
    }

    pub fn client_brand(&self, id: i32) -> Option<String> {
        self.channels(id)?.lock().unwrap().brand.clone()
    }
    pub fn send_payload(&self, id: i32, channel: &str, data: &[u8]) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let Some(packet) = custom::payload(channel, data) else {
            return false;
        };
        channels.lock().unwrap().reliable(packet)
    }
    /// Queue an encoded play packet or one length-delimited virtual bundle.
    pub fn send_virtual_packet(&self, id: i32, mut bytes: &[u8]) -> bool {
        let size = bytes.len();
        if size > 1024 * 1024 {
            return false;
        }
        let Ok(packet_id) = crate::protocol::varint(&mut bytes, 5) else {
            return false;
        };
        let delivery = if packet_id == 0 {
            let Some(packets) = virtual_bundle(bytes) else { return false };
            Delivery::VirtualBundle(packets)
        } else {
            let Some(packet) = virtual_packet(packet_id, bytes) else { return false };
            Delivery::Virtual(packet)
        };
        self.channels(id).is_some_and(|channels| channels.lock().unwrap().push(delivery, size))
    }
    pub fn request_cookie(&self, id: i32, key: &str) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let Some(key) = crate::commands::stopwatch_id(key) else {
            return false;
        };
        let mut channels = channels.lock().unwrap();
        let Some(packet) = custom::cookie_packet(&key, None) else {
            return false;
        };
        if channels.pending >= 1024 || !channels.enqueue(packet) {
            return false;
        }
        *channels.cookies.entry(key).or_default() += 1;
        channels.pending += 1;
        true
    }
    pub fn store_cookie(&self, id: i32, key: &str, data: &[u8]) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let Some(key) = crate::commands::stopwatch_id(key) else {
            return false;
        };
        let Some(packet) = custom::cookie_packet(&key, Some(data)) else {
            return false;
        };
        channels.lock().unwrap().enqueue(packet)
    }
}

fn virtual_packet(id: u32, payload: &[u8]) -> Option<Packet> {
    let registration = crate::protocol_game::CLIENTBOUND_TEMPLATE.by_id(id as i32)?;
    (!registration.packet_type.is_terminal() && id != 0).then(|| Packet {
        id,
        payload: payload.to_vec(),
    })
}

fn virtual_bundle(mut bytes: &[u8]) -> Option<Vec<Packet>> {
    let delimiter = || Packet { id: 0, payload: Vec::new() };
    let mut packets = vec![delimiter()];
    while !bytes.is_empty() {
        if packets.len() > 4096 {
            return None;
        }
        let length = crate::protocol::varint(&mut bytes, 5).ok()? as usize;
        let (mut packet, remainder) = bytes.split_at_checked(length)?;
        bytes = remainder;
        let id = crate::protocol::varint(&mut packet, 5).ok()?;
        packets.push(virtual_packet(id, packet)?);
    }
    if packets.len() == 1 {
        return None;
    }
    packets.push(delimiter());
    Some(packets)
}

impl Slot {
    pub(in crate::play) fn packet_interceptor(&self) -> Arc<game::PacketInterceptor> {
        self.channels.lock().unwrap().interceptor.clone()
    }

    pub(in crate::play) fn set_brand(&self, brand: String) {
        self.channels.lock().unwrap().brand = Some(brand)
    }
    pub(in crate::play) fn take_cookie(&self, key: &str) -> bool {
        let mut channels = self.channels.lock().unwrap();
        let Some(count) = channels.cookies.get_mut(key) else {
            return false;
        };
        *count -= 1;
        if *count == 0 {
            channels.cookies.remove(key);
        }
        channels.pending -= 1;
        true
    }
    pub(in crate::play) fn scoreboard_queued(&self) -> bool {
        let channels = self.channels.lock().unwrap();
        channels.private_board || channels.outbox.iter().any(|(entry, _)| {
            matches!(entry, Delivery::Scoreboard(_) | Delivery::ScoreThrough(_))
        })
    }

    #[cfg(test)]
    pub(in crate::play) fn take_channel_packets(&self) -> Vec<(Packet, bool)> {
        self.play_packets(|_, _, _| Ok(())).unwrap()
    }

    pub(in crate::play) fn play_packets(
        &self,
        mut scoreboard: impl FnMut(Option<bool>, u64, &mut Vec<(Packet, bool)>) -> std::io::Result<()>,
    ) -> std::io::Result<Vec<(Packet, bool)>> {
        let dimension = self.dimension();
        let outbox = {
            let mut channels = self.channels.lock().unwrap();
            channels.compass_pending = false;
            channels.drain_window()
        };
        let mut packets = Vec::new();
        for delivery in outbox {
            match delivery {
                Delivery::Scoreboard(private) => scoreboard(Some(private), 0, &mut packets)?,
                Delivery::ScoreThrough(end) => scoreboard(None, end, &mut packets)?,
                Delivery::Packet(packet) if packet.id != u32::MAX => packets.push((packet, false)),
                Delivery::Virtual(packet) => packets.push((packet, true)),
                Delivery::VirtualBundle(bundle) => packets.extend(bundle.into_iter().map(|packet| (packet, true))),
                Delivery::Bundle(batch) => packets.extend(batch.into_iter().map(|p| (p, false))),
                Delivery::Blocks(world, batch) if world == dimension => {
                    packets.extend(batch.into_iter().map(|packet| (packet, false)))
                }
                _ => {}
            }
        }
        Ok(packets)
    }
}

impl PlayerEntities {
    pub fn push_resource_pack(
        &self,
        id: i32,
        uuid: [u8; 16],
        url: &str,
        hash: &str,
        required: bool,
        prompt: Option<Vec<u8>>,
    ) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let Some(packet) = custom::pack_push(uuid, url, hash, required, prompt.as_deref()) else {
            return false;
        };
        channels.lock().unwrap().enqueue(packet)
    }
    pub fn pop_resource_pack(&self, id: i32, uuid: Option<[u8; 16]>) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        channels.lock().unwrap().enqueue(custom::pack_pop(uuid))
    }
    pub fn resource_pack_bundle(
        &self,
        id: i32,
        pushes: Vec<ResourcePackPush>,
        pops: Vec<[u8; 16]>,
    ) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        let count = pushes.len() + pops.len();
        if count > 4096 {
            return false;
        }
        if count == 0 {
            return true;
        }
        // Build before taking the lock so a bad entry cannot strand the client inside a bundle.
        let mut packets = Vec::with_capacity(count + 2);
        packets.push(Packet {
            id: 0,
            payload: Vec::new(),
        });
        packets.extend(pops.into_iter().map(|id| custom::pack_pop(Some(id))));
        for (uuid, url, hash, required, prompt) in pushes {
            let Some(packet) = custom::pack_push(uuid, &url, &hash, required, prompt.as_deref())
            else {
                return false;
            };
            packets.push(packet);
        }
        packets.push(Packet {
            id: 0,
            payload: Vec::new(),
        });
        let bytes = packets.iter().map(|p| p.payload.len()).sum::<usize>();
        channels
            .lock()
            .unwrap()
            .push(Delivery::Bundle(packets), bytes)
    }

    pub fn resource_pack_status(&self, id: i32) -> Option<u8> {
        self.channels(id)?.lock().unwrap().pack_status
    }
}
impl Slot {
    pub(in crate::play) fn set_pack_status(&self, status: Option<u8>) -> Option<u8> {
        std::mem::replace(&mut self.channels.lock().unwrap().pack_status, status)
    }
}

// The recipient serializes its own player state on the next connection pass.
// Binding the return path to the login avoids an entity-id reuse after logout.
pub(in crate::play) struct TagQuery {
    requester: std::sync::Weak<Mutex<Channels>>,
    pub dimension: crate::level::BuiltinDimension,
    pub transaction: u32,
}
impl TagQuery {
    pub(in crate::play) fn reply(self, packet: Packet) {
        if let Some(requester) = self.requester.upgrade() {
            requester.lock().unwrap().enqueue(packet);
        }
    }
}
impl Slot {
    pub(in crate::play) fn query_player(&self, id: i32, transaction: u32) -> bool {
        let dimension = self.dimension();
        let Some(peer) = self
            .roster
            .peers
            .lock()
            .unwrap()
            .get(&id)
            .filter(|p| p.dimension == dimension && p.pose.is_some() && !p.quitting)
            .map(|p| p.channels.clone())
        else {
            return false;
        };
        let mut target = peer.lock().unwrap();
        if target.queries.len() < 64 {
            target.queries.push(TagQuery {
                requester: Arc::downgrade(&self.channels),
                dimension,
                transaction,
            });
        }
        true
    }
    pub(in crate::play) fn take_queries(&self) -> Vec<TagQuery> {
        std::mem::take(&mut self.channels.lock().unwrap().queries)
    }
}

/// These two packets use trusted component codecs on the plugin side.
/// The plugin cannot choose an arbitrary packet type or raw frame.
impl PlayerEntities {
    pub fn send_server_links(&self, id: i32, encoded: &[u8]) -> bool {
        self.connection_notice(id, 140, encoded)
    }
    pub fn send_report_details(&self, id: i32, encoded: &[u8]) -> bool {
        self.connection_notice(id, 139, encoded)
    }
    pub fn configuration_transfer(&self, id: i32, host: &str, port: u16) -> bool {
        let Some(data) = super::transfer_payload(host, port) else {
            return false;
        };
        self.connection_notice(id, 132, &data)
    }
    pub fn configuration_disconnect(&self, id: i32, component: &[u8]) -> bool {
        self.connection_notice(id, 32, component)
    }
    pub fn configuration_clear_chat(&self, id: i32) -> bool {
        self.connection_notice(id, u32::MAX, &[])
    }
    fn connection_notice(&self, id: i32, kind: u32, data: &[u8]) -> bool {
        let Some(channels) = self.channels(id) else {
            return false;
        };
        if data.len() > 1048576 {
            return false;
        }
        channels.lock().unwrap().enqueue(Packet {
            id: kind,
            payload: data.to_vec(),
        })
    }
}

impl Slot {
    pub(in crate::play) fn take_configuration_packets(&self) -> Vec<Packet> {
        // Preserve ordering across independent plugin APIs. Unrelated play
        // messages remain queued until this login enters the game.
        let mut channels = self.channels.lock().unwrap();
        let mut ready = Vec::new();
        for (delivery, bytes) in std::mem::take(&mut channels.outbox) {
            if let Delivery::Bundle(packets) = delivery {
                // Configuration has no bundle delimiters.
                channels.bytes -= bytes;
                for mut packet in packets.into_iter().filter(|p| p.id != 0) {
                    packet.id = if packet.id == 81 { 8 } else { 9 };
                    ready.push(packet);
                }
                continue;
            }
            let Delivery::Packet(mut packet) = delivery else {
                channels.outbox.push_back((delivery, bytes));
                continue;
            };
            packet.id = match packet.id {
                21 => 0,
                24 => 1,
                32 => 2,
                u32::MAX => 6,
                81 => 8,
                82 => 9,
                122 => 11,
                132 => 12,
                139 => 16,
                140 => 17,
                _ => {
                    channels.outbox.push_back((Delivery::Packet(packet), bytes));
                    continue;
                }
            };
            channels.bytes -= packet.payload.len();
            ready.push(packet);
        }
        ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_and_scoreboard_bursts_retry_in_order_across_both_limits() {
        let mut queue = Channels::default();
        for n in 0..600u32 {
            let packet = if n % 2 == 0 {
                custom::payload("probe:burst", &vec![n as u8; 20000]).unwrap()
            } else {
                Packet {
                    id: 100,
                    payload: n.to_be_bytes().to_vec(),
                }
            };
            assert!(queue.reliable(packet));
        }
        let mut received = 0u32;
        while !queue.outbox.is_empty() {
            let batch = queue.drain_window();
            assert!(!batch.is_empty() && batch.len() <= 256);
            for item in batch {
                let Delivery::Packet(packet) = item else {
                    panic!()
                };
                if received % 2 == 0 {
                    assert_eq!(
                        packet,
                        custom::payload("probe:burst", &vec![received as u8; 20000]).unwrap()
                    );
                } else {
                    assert_eq!(packet.payload, received.to_be_bytes());
                }
                received += 1;
            }
        }
        assert_eq!((received, queue.bytes), (600, 0));
    }
}

#[test]
fn virtual_book_bundle_keeps_slot_replacement_open_and_restore_together() {
    let packets = virtual_bundle(&[3, 110, 2, 9, 2, 59, 0, 3, 110, 2, 0]).unwrap();
    let ordered: Vec<_> = packets.iter().map(|packet| (packet.id, packet.payload.as_slice())).collect();
    assert_eq!(ordered, [(0, &[][..]), (110, &[2, 9]), (59, &[0]), (110, &[2, 0]), (0, &[])]);
    assert!(virtual_bundle(&[1, 0]).is_none());
    assert!(virtual_bundle(&[3, 110, 2]).is_none());
    assert!(virtual_bundle(&[]).is_none());
    assert!(virtual_packet(143, &[1]).is_some());
    assert!(virtual_packet(142, &[]).is_some());
}
